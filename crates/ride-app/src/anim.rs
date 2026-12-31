//! High-performance, zero-idle-CPU animation engine for R.IDE.
//!
//! Design goals:
//! - **Monitor refresh-rate aware**: Adapts frame pacing to 60/120/144/165/240 Hz.
//! - **Zero CPU when idle**: `next_frame_deadline()` returns `None` once all
//!   animations settle, allowing `winit` to sleep in `ControlFlow::Wait`.
//! - **Lag-spike safe**: Clamps `dt` and substeps spring physics at <= 1/240 s so
//!   waking from idle or hitting a slow frame never causes overshoot or explosion.
//! - **Global toggle & speed scaling**: Respects `RideConfig::animations_enabled`
//!   and `RideConfig::animation_speed`.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

const MAX_DT: f32 = 0.05;
const MAX_SPRING_SUBSTEP: f32 = 1.0 / 240.0;
const DYNAMIC_MAP_PRUNE_THRESHOLD: usize = 256;

/// Standard easing curves for duration-based `Tween` animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Easing {
    Linear,
    EaseInQuad,
    EaseOutQuad,
    EaseInOutQuad,
    EaseOutCubic,
    EaseInOutCubic,
    EaseOutQuart,
    EaseOutExpo,
    EaseOutBack,
    EaseInOutSine,
}

impl Easing {
    #[inline]
    pub fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseInQuad => t * t,
            Self::EaseOutQuad => 1.0 - (1.0 - t) * (1.0 - t),
            Self::EaseInOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) * 0.5
                }
            }
            Self::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Self::EaseInOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
                }
            }
            Self::EaseOutQuart => 1.0 - (1.0 - t).powi(4),
            Self::EaseOutExpo => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2.0_f32.powf(-10.0 * t)
                }
            }
            Self::EaseOutBack => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2)
            }
            Self::EaseInOutSine => -((std::f32::consts::PI * t).cos() - 1.0) * 0.5,
        }
    }
}

/// Physical parameters for a damped harmonic oscillator (`Spring`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    pub epsilon: f32,
}

#[allow(dead_code)]
impl SpringConfig {
    /// Crisp UI controls, tabs, menus, switches.
    pub const SNAPPY: Self = Self {
        stiffness: 420.0,
        damping: 32.0,
        mass: 1.0,
        epsilon: 0.002,
    };

    /// Smooth panels, sidebars, drawers, modals.
    pub const SMOOTH: Self = Self {
        stiffness: 260.0,
        damping: 29.0,
        mass: 1.0,
        epsilon: 0.002,
    };

    /// Subtle overshoot for playful badges, pills, and focus indicators.
    pub const BOUNCY: Self = Self {
        stiffness: 340.0,
        damping: 20.0,
        mass: 1.0,
        epsilon: 0.002,
    };

    /// Ultra-responsive, critically damped text caret gliding (snappy ~55ms settle, zero bounce).
    pub const CARET: Self = Self {
        stiffness: 1150.0,
        damping: 64.0,
        mass: 1.0,
        epsilon: 0.12,
    };

    /// Buttery scroll inertia without bouncy overshoot.
    pub const SCROLL: Self = Self {
        stiffness: 210.0,
        damping: 29.0,
        mass: 1.0,
        epsilon: 0.1,
    };

    /// Slow, gentle ambient transitions.
    pub const GENTLE: Self = Self {
        stiffness: 140.0,
        damping: 22.0,
        mass: 1.0,
        epsilon: 0.002,
    };
}

/// 1D substepped spring animation.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct Spring {
    value: f32,
    target: f32,
    velocity: f32,
    config: SpringConfig,
    settled: bool,
}

#[allow(dead_code)]
impl Spring {
    pub const fn new(initial: f32, config: SpringConfig) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            config,
            settled: true,
        }
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    #[inline]
    pub fn target(&self) -> f32 {
        self.target
    }

    #[inline]
    pub fn velocity(&self) -> f32 {
        self.velocity
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        !self.settled
    }

    /// Sets a new target and wakes the spring if it differs from the current state.
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
        if (self.target - self.value).abs() > self.config.epsilon
            || self.velocity.abs() > self.config.epsilon
        {
            self.settled = false;
        }
    }

    /// Immediately snaps value and target, clearing velocity.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
        self.settled = true;
    }

    /// Adds an instantaneous velocity kick (e.g. scroll wheel or tactile tap).
    pub fn impulse(&mut self, delta_v: f32) {
        self.velocity += delta_v;
        if self.velocity.abs() > self.config.epsilon {
            self.settled = false;
        }
    }

    /// Advances the spring by `dt` seconds. Returns `true` if still animating.
    pub fn step(&mut self, dt: f32, enabled: bool) -> bool {
        if self.settled {
            return false;
        }
        if !enabled || dt <= 0.0 {
            self.snap(self.target);
            return false;
        }

        let mut remaining = dt.min(MAX_DT);
        let inv_mass = 1.0 / self.config.mass.max(0.01);
        while remaining > 0.0 {
            let h = remaining.min(MAX_SPRING_SUBSTEP);
            let displacement = self.value - self.target;
            let accel = (-self.config.stiffness * displacement - self.config.damping * self.velocity)
                * inv_mass;
            self.velocity += accel * h;
            self.value += self.velocity * h;
            remaining -= h;
        }

        let eps = self.config.epsilon;
        if (self.value - self.target).abs() <= eps && self.velocity.abs() <= eps * 10.0 {
            self.value = self.target;
            self.velocity = 0.0;
            self.settled = true;
            false
        } else {
            true
        }
    }
}

/// 2D spring helper for cursor positions, floating highlights, and drag ghosts.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct Spring2D {
    pub x: Spring,
    pub y: Spring,
}

#[allow(dead_code)]
impl Spring2D {
    pub const fn new(x: f32, y: f32, config: SpringConfig) -> Self {
        Self {
            x: Spring::new(x, config),
            y: Spring::new(y, config),
        }
    }

    #[inline]
    pub fn value(&self) -> (f32, f32) {
        (self.x.value(), self.y.value())
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.x.is_active() || self.y.is_active()
    }

    pub fn set_target(&mut self, x: f32, y: f32) {
        self.x.set_target(x);
        self.y.set_target(y);
    }

    pub fn snap(&mut self, x: f32, y: f32) {
        self.x.snap(x);
        self.y.snap(y);
    }

    /// Shifts current position and target by `(dx, dy)` immediately without
    /// altering velocity (used to keep the spring locked during viewport scroll).
    pub fn offset_by(&mut self, dx: f32, dy: f32) {
        self.x.value += dx;
        self.x.target += dx;
        self.y.value += dy;
        self.y.target += dy;
    }

    pub fn step(&mut self, dt: f32, enabled: bool) -> bool {
        let ax = self.x.step(dt, enabled);
        let ay = self.y.step(dt, enabled);
        ax || ay
    }
}

/// Duration-based eased interpolation.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct Tween {
    from: f32,
    to: f32,
    duration: f32,
    elapsed: f32,
    easing: Easing,
    active: bool,
}

#[allow(dead_code)]
impl Tween {
    pub const fn settled(value: f32, duration: f32, easing: Easing) -> Self {
        Self {
            from: value,
            to: value,
            duration,
            elapsed: duration,
            easing,
            active: false,
        }
    }

    pub fn from_to(from: f32, to: f32, duration: f32, easing: Easing) -> Self {
        let dur = duration.max(0.001);
        let active = (to - from).abs() > 0.0001;
        Self {
            from,
            to,
            duration: dur,
            elapsed: if active { 0.0 } else { dur },
            easing,
            active,
        }
    }

    #[inline]
    pub fn progress(&self) -> f32 {
        if self.duration <= 0.0 {
            1.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }

    #[inline]
    pub fn value(&self) -> f32 {
        if !self.active {
            return self.to;
        }
        let eased = self.easing.sample(self.progress());
        self.from + (self.to - self.from) * eased
    }

    #[inline]
    pub fn target(&self) -> f32 {
        self.to
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Starts a new transition from the current interpolated value toward `target`.
    pub fn retarget(&mut self, target: f32, duration: f32, easing: Easing) {
        let cur = self.value();
        if (target - cur).abs() <= 0.0001 {
            self.snap(target);
            return;
        }
        self.from = cur;
        self.to = target;
        self.duration = duration.max(0.001);
        self.elapsed = 0.0;
        self.easing = easing;
        self.active = true;
    }

    pub fn snap(&mut self, value: f32) {
        self.from = value;
        self.to = value;
        self.elapsed = self.duration;
        self.active = false;
    }

    pub fn step(&mut self, dt: f32, enabled: bool) -> bool {
        if !self.active {
            return false;
        }
        if !enabled {
            self.snap(self.to);
            return false;
        }
        self.elapsed += dt.max(0.0);
        if self.elapsed >= self.duration {
            self.elapsed = self.duration;
            self.active = false;
            false
        } else {
            true
        }
    }
}

/// Framerate-independent exponential smoothing (`1 - e^(-rate * dt)`).
/// Ideal for hover highlights, opacity fades, and zero-overshoot smooth scroll.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct SmoothValue {
    value: f32,
    target: f32,
    rate: f32,
    epsilon: f32,
    settled: bool,
}

#[allow(dead_code)]
impl SmoothValue {
    pub const fn new(initial: f32, rate: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            rate,
            epsilon: 0.002,
            settled: true,
        }
    }

    pub const fn with_epsilon(mut self, epsilon: f32) -> Self {
        self.epsilon = epsilon;
        self
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    #[inline]
    pub fn target(&self) -> f32 {
        self.target
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        !self.settled
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
        if (self.target - self.value).abs() > self.epsilon {
            self.settled = false;
        }
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.settled = true;
    }

    pub fn step(&mut self, dt: f32, enabled: bool) -> bool {
        if self.settled {
            return false;
        }
        if !enabled || dt <= 0.0 {
            self.snap(self.target);
            return false;
        }
        let alpha = 1.0 - (-self.rate * dt.min(MAX_DT)).exp();
        self.value += (self.target - self.value) * alpha;
        if (self.target - self.value).abs() <= self.epsilon {
            self.value = self.target;
            self.settled = true;
            false
        } else {
            true
        }
    }
}

/// Generates a deterministic 64-bit animation key from a namespace and numeric ID.
#[inline]
#[allow(dead_code)]
pub fn anim_key(namespace: u64, id: u64) -> u64 {
    let mut h = DefaultHasher::new();
    namespace.hash(&mut h);
    id.hash(&mut h);
    h.finish()
}

/// Generates a deterministic 64-bit animation key from a namespace and string ID.
#[inline]
#[allow(dead_code)]
pub fn anim_key_str(namespace: u64, id: &str) -> u64 {
    let mut h = DefaultHasher::new();
    namespace.hash(&mut h);
    id.hash(&mut h);
    h.finish()
}

/// Startup splash animation:
/// 1. Logo card pops in (`0.00s..0.20s`)
/// 2. Luminous LED strip orbits around the rounded logo frame (`0.06s..0.72s`)
/// 3. Logo card expands to full window and morphs into the live editor (`0.68s..1.05s`)
#[derive(Debug, Clone, Copy)]
pub struct SplashAnim {
    elapsed: f32,
    duration: f32,
    active: bool,
    first_frame_pending: bool,
}

impl SplashAnim {
    pub const TOTAL_DURATION: f32 = 1.15;

    pub const fn new() -> Self {
        Self {
            elapsed: 0.0,
            duration: Self::TOTAL_DURATION,
            active: true,
            first_frame_pending: true,
        }
    }

    pub fn restart(&mut self) {
        self.elapsed = 0.0;
        self.duration = Self::TOTAL_DURATION;
        self.active = true;
        self.first_frame_pending = true;
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    #[inline]
    #[allow(dead_code)]
    pub fn progress(&self) -> f32 {
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }

    pub fn step(&mut self, dt: f32, enabled: bool) -> bool {
        if !self.active {
            return false;
        }
        if !enabled {
            self.elapsed = self.duration;
            self.active = false;
            self.first_frame_pending = false;
            return false;
        }
        // Render frame 0 at t=0 so the entrance never gets clipped by window map delay.
        if self.first_frame_pending {
            self.first_frame_pending = false;
            return true;
        }
        self.elapsed += dt.max(0.0);
        if self.elapsed >= self.duration {
            self.elapsed = self.duration;
            self.active = false;
            false
        } else {
            true
        }
    }
}

/// Smoothly gliding editor caret backed by a critically damped `Spring2D`.
#[derive(Debug, Clone, Copy)]
pub struct CaretAnim {
    pos: Spring2D,
    initialized: bool,
    last_tab: usize,
    last_scroll_y: f32,
    last_h_offset_cols: usize,
    last_ed_origin: (f32, f32),
}

impl CaretAnim {
    pub const fn new() -> Self {
        Self {
            pos: Spring2D::new(0.0, 0.0, SpringConfig::CARET),
            initialized: false,
            last_tab: usize::MAX,
            last_scroll_y: 0.0,
            last_h_offset_cols: 0,
            last_ed_origin: (0.0, 0.0),
        }
    }

    #[inline]
    pub fn position(&self) -> (f32, f32) {
        self.pos.value()
    }

    #[inline]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Updates the caret's target screen position, preserving viewport scroll lock
    /// and snapping on tab switches, layout shifts, or huge jumps.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_target(
        &mut self,
        tab_idx: usize,
        target_x: f32,
        target_y: f32,
        scroll_y: f32,
        h_offset_cols: usize,
        char_width: f32,
        ed_origin: (f32, f32),
        scale: f32,
        enabled: bool,
    ) -> bool {
        let layout_moved = (ed_origin.0 - self.last_ed_origin.0).abs() > 1.0
            || (ed_origin.1 - self.last_ed_origin.1).abs() > 1.0;

        if !self.initialized || !enabled || tab_idx != self.last_tab || layout_moved {
            self.pos.snap(target_x, target_y);
            self.initialized = true;
            self.last_tab = tab_idx;
            self.last_scroll_y = scroll_y;
            self.last_h_offset_cols = h_offset_cols;
            self.last_ed_origin = ed_origin;
            return false;
        }

        // Compensate for viewport scrolling so the caret never lags behind scrolled text
        let d_scroll_y = scroll_y - self.last_scroll_y;
        let d_h_px = (h_offset_cols as f32 - self.last_h_offset_cols as f32) * char_width;
        if d_scroll_y.abs() > 0.01 || d_h_px.abs() > 0.01 {
            self.pos.offset_by(-d_h_px, -d_scroll_y);
        }
        self.last_scroll_y = scroll_y;
        self.last_h_offset_cols = h_offset_cols;
        self.last_ed_origin = ed_origin;

        // Snap on huge jumps (e.g. Go to Definition across 200 lines)
        let (cur_x, cur_y) = self.pos.value();
        let jump_limit = 420.0 * scale.max(1.0);
        if (target_y - cur_y).abs() > jump_limit || (target_x - cur_x).abs() > jump_limit * 1.5 {
            self.pos.snap(target_x, target_y);
            return false;
        }

        self.pos.set_target(target_x, target_y);
        self.pos.is_active()
    }

    pub fn step(&mut self, dt: f32, enabled: bool) -> bool {
        if !self.initialized {
            return false;
        }
        self.pos.step(dt, enabled)
    }
}

/// Short-lived slide-in animation for a newly typed character.
#[derive(Debug, Clone, Copy)]
pub struct TypedGlyphAnim {
    pub tab_idx: usize,
    pub line: usize,
    pub vis_col: usize,
    elapsed: f32,
    duration: f32,
}

impl TypedGlyphAnim {
    pub const DURATION: f32 = 0.085;

    pub const fn new(tab_idx: usize, line: usize, vis_col: usize) -> Self {
        Self {
            tab_idx,
            line,
            vis_col,
            elapsed: 0.0,
            duration: Self::DURATION,
        }
    }

    #[inline]
    pub fn progress(&self) -> f32 {
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.elapsed += dt.max(0.0);
        self.elapsed < self.duration
    }
}

/// Per-frame animation settings passed from `RideConfig` into `AnimEngine::tick`.
#[derive(Debug, Clone, Copy)]
pub struct AnimSettings {
    pub enabled: bool,
    pub global_speed: f32,
    pub typing_enabled: bool,
    pub typing_speed: f32,
}

impl Default for AnimSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            global_speed: 1.0,
            typing_enabled: true,
            typing_speed: 1.0,
        }
    }
}

/// Central animation runtime owned by `RideApp` and passed read-only into `UiSnapshot`.
///
/// New named animations can be added either as typed fields directly on `AnimEngine`
/// (zero-overhead hot paths) or via the keyed `smooth_to` / `spring_to` maps for
/// dynamic per-item animations (tabs, file tree rows, buttons, etc.).
pub struct AnimEngine {
    pub splash: SplashAnim,
    pub caret: CaretAnim,
    typed_glyphs: Vec<TypedGlyphAnim>,

    // Focus & organic caret breathing blink (auto-stops after 12s idle for 0% CPU)
    pub window_focused: bool,
    caret_idle_secs: f32,

    // Active line + gutter accent smooth Y glide
    pub active_line_y: SmoothValue,
    active_line_init: bool,
    active_line_last_tab: usize,
    active_line_last_scroll_y: f32,
    active_line_last_ed_y: f32,

    // Smooth vertical editor scroll (hybrid: LineDelta smooth, PixelDelta instant)
    pub scroll_y_target: Option<(usize, f32)>,

    // Scrollbar auto-fade & hover expand
    scrollbar_hold: f32,
    pub scrollbar_alpha: SmoothValue,
    pub scrollbar_width: SmoothValue,

    // Sidebar & Terminal smooth open/close
    pub sidebar_w: Spring,
    pub terminal_h: Spring,
    panels_initialized: bool,

    // Tab bar sliding active indicator
    pub tab_ind_x: Spring,
    pub tab_ind_w: Spring,
    tab_ind_init: bool,

    // Bottom panel (TERMINAL | PROBLEMS) sliding underline
    pub bottom_tab_x: Spring,
    pub bottom_tab_w: Spring,
    bottom_tab_init: bool,

    // Command Palette open/close & sliding selection
    pub palette_open: SmoothValue,
    pub palette_sel_y: Spring,
    palette_sel_init: bool,

    // Autocomplete popup & sliding selection
    pub ac_open: SmoothValue,
    pub ac_sel_y: Spring,
    ac_sel_init: bool,

    // Top dropdown & context menu unfold
    pub menu_open: SmoothValue,
    last_menu_id: u64,

    // Find/Replace bar slide-in & height
    pub find_open: SmoothValue,
    pub find_h: Spring,

    // Status bar notification pill ("Saved ...")
    toast_elapsed: f32,
    toast_active: bool,

    // Settings category sliding indicator
    pub settings_cat_y: Spring,
    settings_cat_init: bool,

    refresh_rate_hz: f32,
    last_tick: Instant,
    elapsed: f64,
    dt: f32,
    active: bool,
    was_idle: bool,
    continuous_until: Option<Instant>,
    smooth_map: HashMap<u64, SmoothValue>,
    spring_map: HashMap<u64, Spring>,
}

#[allow(dead_code)]
impl AnimEngine {
    pub fn new() -> Self {
        Self {
            splash: SplashAnim::new(),
            caret: CaretAnim::new(),
            typed_glyphs: Vec::with_capacity(32),
            window_focused: true,
            caret_idle_secs: 0.0,
            active_line_y: SmoothValue::new(0.0, 28.0).with_epsilon(0.2),
            active_line_init: false,
            active_line_last_tab: usize::MAX,
            active_line_last_scroll_y: 0.0,
            active_line_last_ed_y: 0.0,
            scroll_y_target: None,
            scrollbar_hold: 0.0,
            scrollbar_alpha: SmoothValue::new(0.22, 14.0),
            scrollbar_width: SmoothValue::new(5.0, 20.0),
            sidebar_w: Spring::new(248.0, SpringConfig::SMOOTH),
            terminal_h: Spring::new(215.0, SpringConfig::SMOOTH),
            panels_initialized: false,
            tab_ind_x: Spring::new(0.0, SpringConfig::SNAPPY),
            tab_ind_w: Spring::new(0.0, SpringConfig::SNAPPY),
            tab_ind_init: false,
            bottom_tab_x: Spring::new(0.0, SpringConfig::SNAPPY),
            bottom_tab_w: Spring::new(0.0, SpringConfig::SNAPPY),
            bottom_tab_init: false,
            palette_open: SmoothValue::new(0.0, 26.0),
            palette_sel_y: Spring::new(0.0, SpringConfig::SNAPPY),
            palette_sel_init: false,
            ac_open: SmoothValue::new(0.0, 30.0),
            ac_sel_y: Spring::new(0.0, SpringConfig::SNAPPY),
            ac_sel_init: false,
            menu_open: SmoothValue::new(0.0, 32.0),
            last_menu_id: 0,
            find_open: SmoothValue::new(0.0, 28.0),
            find_h: Spring::new(36.0, SpringConfig::SNAPPY),
            toast_elapsed: 0.0,
            toast_active: false,
            settings_cat_y: Spring::new(0.0, SpringConfig::SNAPPY),
            settings_cat_init: false,
            refresh_rate_hz: 60.0,
            last_tick: Instant::now(),
            elapsed: 0.0,
            dt: 1.0 / 60.0,
            active: true,
            was_idle: true,
            continuous_until: None,
            smooth_map: HashMap::with_capacity(64),
            spring_map: HashMap::with_capacity(32),
        }
    }

    /// Resets the caret blink timer to fully opaque (call on typing or cursor move).
    #[inline]
    pub fn reset_caret_blink(&mut self) {
        self.caret_idle_secs = 0.0;
    }

    /// Returns organic breathing caret alpha (`0.26..=1.0`).
    /// Solid `1.0` while typing/moving (`< 0.52s`), gently breathes when idle,
    /// and settles back to `1.0` after 12s or when unfocused (0% idle CPU).
    pub fn caret_alpha(&self, enabled: bool) -> f32 {
        if !enabled || !self.window_focused || self.caret_idle_secs < 0.52 || self.caret_idle_secs >= 12.0 {
            return 1.0;
        }
        let phase = (self.caret_idle_secs - 0.52) / 1.05;
        let wave = 0.5 + 0.5 * (phase * std::f32::consts::TAU).cos();
        0.26 + 0.74 * wave
    }

    /// Triggers the status bar notification pill (160ms in -> 1.6s hold -> 250ms out).
    pub fn trigger_status_toast(&mut self) {
        self.toast_elapsed = 0.0;
        self.toast_active = true;
        self.active = true;
    }

    /// Returns current status bar toast pill opacity (`0.0..=1.0`).
    pub fn status_toast_alpha(&self) -> f32 {
        if !self.toast_active {
            return 0.0;
        }
        let t = self.toast_elapsed;
        if t < 0.16 {
            Easing::EaseOutCubic.sample(t / 0.16)
        } else if t < 1.76 {
            1.0
        } else if t < 2.01 {
            1.0 - Easing::EaseOutCubic.sample((t - 1.76) / 0.25)
        } else {
            0.0
        }
    }

    /// Marks editor scrolling activity so the scrollbar brightens and holds briefly.
    pub fn notify_editor_scroll(&mut self) {
        self.scrollbar_hold = 0.95;
        self.active = true;
    }

    /// Syncs the smoothly gliding active-line Y coordinate, compensating for viewport scroll.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_active_line_y(
        &mut self,
        tab_idx: usize,
        target_y: f32,
        scroll_y: f32,
        ed_y: f32,
        scale: f32,
        enabled: bool,
    ) {
        let layout_moved = (ed_y - self.active_line_last_ed_y).abs() > 1.0;
        if !self.active_line_init || !enabled || tab_idx != self.active_line_last_tab || layout_moved {
            self.active_line_y.snap(target_y);
            self.active_line_init = true;
            self.active_line_last_tab = tab_idx;
            self.active_line_last_scroll_y = scroll_y;
            self.active_line_last_ed_y = ed_y;
            return;
        }
        let d_scroll = scroll_y - self.active_line_last_scroll_y;
        if d_scroll.abs() > 0.01 {
            let shifted = self.active_line_y.value() - d_scroll;
            self.active_line_y.snap(shifted);
        }
        self.active_line_last_scroll_y = scroll_y;
        self.active_line_last_ed_y = ed_y;

        if (target_y - self.active_line_y.value()).abs() > 420.0 * scale.max(1.0) {
            self.active_line_y.snap(target_y);
            return;
        }
        self.active_line_y.set_target(target_y);
        if self.active_line_y.is_active() {
            self.active = true;
        }
    }

    /// Syncs animated sidebar width & terminal height (snaps while dragging a splitter).
    pub fn sync_panels(
        &mut self,
        target_sidebar_w: f32,
        target_terminal_h: f32,
        dragging_splitter: bool,
        enabled: bool,
    ) {
        if !self.panels_initialized || !enabled || dragging_splitter {
            self.sidebar_w.snap(target_sidebar_w);
            self.terminal_h.snap(target_terminal_h);
            self.panels_initialized = true;
            return;
        }
        self.sidebar_w.set_target(target_sidebar_w);
        self.terminal_h.set_target(target_terminal_h);
        if self.sidebar_w.is_active() || self.terminal_h.is_active() {
            self.active = true;
        }
    }

    pub fn sync_tab_indicator(&mut self, x: f32, w: f32, enabled: bool) {
        if !self.tab_ind_init || !enabled || (x - self.tab_ind_x.value()).abs() > 800.0 {
            self.tab_ind_x.snap(x);
            self.tab_ind_w.snap(w);
            self.tab_ind_init = true;
            return;
        }
        self.tab_ind_x.set_target(x);
        self.tab_ind_w.set_target(w);
        if self.tab_ind_x.is_active() || self.tab_ind_w.is_active() {
            self.active = true;
        }
    }

    pub fn sync_bottom_tab_indicator(&mut self, x: f32, w: f32, enabled: bool) {
        if !self.bottom_tab_init || !enabled {
            self.bottom_tab_x.snap(x);
            self.bottom_tab_w.snap(w);
            self.bottom_tab_init = true;
            return;
        }
        self.bottom_tab_x.set_target(x);
        self.bottom_tab_w.set_target(w);
        if self.bottom_tab_x.is_active() || self.bottom_tab_w.is_active() {
            self.active = true;
        }
    }

    pub fn sync_palette(&mut self, open: bool, sel_y: f32, enabled: bool) {
        let target = if open { 1.0 } else { 0.0 };
        if !enabled {
            self.palette_open.snap(target);
            self.palette_sel_y.snap(sel_y);
            self.palette_sel_init = open;
            return;
        }
        self.palette_open.set_target(target);
        if open {
            if !self.palette_sel_init {
                self.palette_sel_y.snap(sel_y);
                self.palette_sel_init = true;
            } else {
                self.palette_sel_y.set_target(sel_y);
            }
        } else {
            self.palette_sel_init = false;
        }
        if self.palette_open.is_active() || self.palette_sel_y.is_active() {
            self.active = true;
        }
    }

    pub fn sync_autocomplete(&mut self, open: bool, sel_y: f32, enabled: bool) {
        let target = if open { 1.0 } else { 0.0 };
        if !enabled {
            self.ac_open.snap(target);
            self.ac_sel_y.snap(sel_y);
            self.ac_sel_init = open;
            return;
        }
        self.ac_open.set_target(target);
        if open {
            if !self.ac_sel_init {
                self.ac_sel_y.snap(sel_y);
                self.ac_sel_init = true;
            } else {
                self.ac_sel_y.set_target(sel_y);
            }
        } else {
            self.ac_sel_init = false;
        }
        if self.ac_open.is_active() || self.ac_sel_y.is_active() {
            self.active = true;
        }
    }

    pub fn sync_menu(&mut self, menu_id: u64, enabled: bool) {
        if menu_id == 0 {
            self.last_menu_id = 0;
            self.menu_open.snap(0.0);
            return;
        }
        if !enabled {
            self.last_menu_id = menu_id;
            self.menu_open.snap(1.0);
            return;
        }
        if menu_id != self.last_menu_id {
            self.last_menu_id = menu_id;
            self.menu_open.snap(0.0);
            self.menu_open.set_target(1.0);
            self.active = true;
        }
    }

    pub fn sync_find_bar(&mut self, open: bool, target_h: f32, enabled: bool) {
        let target = if open { 1.0 } else { 0.0 };
        if !enabled {
            self.find_open.snap(target);
            self.find_h.snap(target_h);
            return;
        }
        self.find_open.set_target(target);
        if open {
            self.find_h.set_target(target_h);
        } else {
            self.find_h.snap(target_h);
        }
        if self.find_open.is_active() || self.find_h.is_active() {
            self.active = true;
        }
    }

    pub fn sync_settings_cat(&mut self, y: f32, enabled: bool) {
        if !self.settings_cat_init || !enabled {
            self.settings_cat_y.snap(y);
            self.settings_cat_init = true;
            return;
        }
        self.settings_cat_y.set_target(y);
        if self.settings_cat_y.is_active() {
            self.active = true;
        }
    }

    pub fn sync_scrollbar(&mut self, hovered: bool, enabled: bool) {
        let target_a = if hovered {
            1.0
        } else if self.scrollbar_hold > 0.0 {
            0.78
        } else {
            0.22
        };
        let target_w = if hovered { 7.5 } else { 5.0 };
        if !enabled {
            self.scrollbar_alpha.snap(target_a);
            self.scrollbar_width.snap(target_w);
            return;
        }
        self.scrollbar_alpha.set_target(target_a);
        self.scrollbar_width.set_target(target_w);
        if self.scrollbar_alpha.is_active() || self.scrollbar_width.is_active() {
            self.active = true;
        }
    }

    /// Registers a newly typed character at `(tab_idx, line, vis_col)` for slide-in animation.
    /// Shifts any existing animating glyphs at or after `vis_col` on the same line so
    /// mid-line typing never desynchronizes glyph slots.
    pub fn push_typed_glyph(&mut self, tab_idx: usize, line: usize, vis_col: usize) {
        for g in &mut self.typed_glyphs {
            if g.tab_idx == tab_idx && g.line == line && g.vis_col >= vis_col {
                g.vis_col += 1;
            }
        }
        if self.typed_glyphs.len() >= 32 {
            self.typed_glyphs.remove(0);
        }
        self.typed_glyphs
            .push(TypedGlyphAnim::new(tab_idx, line, vis_col));
        self.active = true;
    }

    /// Clears active typed-character animations for a tab (e.g. on delete/enter/paste).
    pub fn clear_typed_glyphs_for_tab(&mut self, tab_idx: usize) {
        self.typed_glyphs.retain(|g| g.tab_idx != tab_idx);
    }

    /// Fast check before scanning a line for animating characters.
    #[inline]
    pub fn has_typed_glyphs_on_line(&self, tab_idx: usize, line: usize) -> bool {
        self.typed_glyphs
            .iter()
            .any(|g| g.tab_idx == tab_idx && g.line == line)
    }

    /// Returns normalized progress `0.0..1.0` if `(tab_idx, line, vis_col)` is animating in.
    #[inline]
    pub fn typed_glyph_progress(&self, tab_idx: usize, line: usize, vis_col: usize) -> Option<f32> {
        self.typed_glyphs
            .iter()
            .find(|g| g.tab_idx == tab_idx && g.line == line && g.vis_col == vis_col)
            .map(|g| g.progress())
    }

    /// Starts (or replays) the startup logo animation cleanly from t = 0.
    pub fn start_splash(&mut self) {
        self.splash.restart();
        self.last_tick = Instant::now();
        self.was_idle = true;
        self.active = true;
    }

    /// Configures frame pacing from the active monitor's refresh rate (clamped 60..=240 Hz).
    pub fn set_refresh_rate(&mut self, hz: f32) {
        if hz.is_finite() && hz > 0.0 {
            self.refresh_rate_hz = hz.clamp(60.0, 240.0);
        }
    }

    #[inline]
    pub fn refresh_rate_hz(&self) -> f32 {
        self.refresh_rate_hz
    }

    #[inline]
    pub fn frame_interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / (self.refresh_rate_hz as f64))
    }

    /// Monotonic animation time in seconds (for cyclic/wave/pulse effects).
    #[inline]
    pub fn time(&self) -> f64 {
        self.elapsed
    }

    /// Last stepped frame delta in seconds (clamped and speed-scaled).
    #[inline]
    pub fn dt(&self) -> f32 {
        self.dt
    }

    /// Returns `true` when at least one animation needs another frame.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Marks the engine active so `about_to_wait` wakes up on the next frame.
    #[inline]
    pub fn mark_active(&mut self) {
        self.active = true;
    }

    /// Keeps the animation loop alive continuously until `deadline` (useful for
    /// cyclic effects like ripples, shimmers, or pulse glows).
    pub fn keep_alive_for(&mut self, now: Instant, duration: Duration) {
        let target = now + duration;
        self.continuous_until = Some(match self.continuous_until {
            Some(existing) if existing > target => existing,
            _ => target,
        });
        self.active = true;
    }

    /// Drives a keyed exponential-smoothing channel toward `target`.
    pub fn smooth_to(&mut self, key: u64, target: f32, rate: f32) {
        let entry = self
            .smooth_map
            .entry(key)
            .or_insert_with(|| SmoothValue::new(target, rate));
        entry.set_target(target);
        if entry.is_active() {
            self.active = true;
        }
    }

    /// Reads a keyed smooth channel (returns `default` if never created).
    #[inline]
    pub fn get_smooth(&self, key: u64, default: f32) -> f32 {
        self.smooth_map
            .get(&key)
            .map(|v| v.value())
            .unwrap_or(default)
    }

    /// Drives a keyed spring channel toward `target`.
    pub fn spring_to(&mut self, key: u64, target: f32, config: SpringConfig) {
        let entry = self
            .spring_map
            .entry(key)
            .or_insert_with(|| Spring::new(target, config));
        entry.set_target(target);
        if entry.is_active() {
            self.active = true;
        }
    }

    /// Reads a keyed spring channel (returns `default` if never created).
    #[inline]
    pub fn get_spring(&self, key: u64, default: f32) -> f32 {
        self.spring_map
            .get(&key)
            .map(|v| v.value())
            .unwrap_or(default)
    }

    /// Advances all animations for the current frame.
    /// Returns `true` if any animation is still running and needs another frame.
    pub fn tick(&mut self, now: Instant, settings: AnimSettings) -> bool {
        let raw_dt = if self.was_idle {
            // Start cleanly near t=0 on wake-up from idle so frame 0 never skips ahead
            0.004
        } else {
            now.saturating_duration_since(self.last_tick)
                .as_secs_f32()
                .min(MAX_DT)
        };
        self.last_tick = now;

        let enabled = settings.enabled;
        let speed_scale = settings.global_speed.clamp(0.25, 4.0);
        let dt = raw_dt * speed_scale;
        let typing_active_flag = enabled && settings.typing_enabled;
        let typing_dt = raw_dt * speed_scale * settings.typing_speed.clamp(0.25, 3.0);
        self.dt = dt;
        self.elapsed += raw_dt as f64;

        let mut any_active = false;

        if self.splash.step(dt, enabled) {
            any_active = true;
        }

        if self.caret.step(typing_dt, typing_active_flag) {
            any_active = true;
        }

        if !typing_active_flag {
            self.typed_glyphs.clear();
        } else if !self.typed_glyphs.is_empty() {
            self.typed_glyphs.retain_mut(|g| g.step(typing_dt));
            if !self.typed_glyphs.is_empty() {
                any_active = true;
            }
        }

        // Organic caret breathing blink (auto-stops after 12s or focus loss -> 0% CPU)
        if enabled && self.window_focused && self.caret.is_initialized() && self.caret_idle_secs < 12.0 {
            self.caret_idle_secs += raw_dt;
            if self.caret_idle_secs < 12.0 {
                any_active = true;
            }
        }

        // Active line & gutter accent smooth Y
        if self.active_line_y.step(dt, enabled) {
            any_active = true;
        }

        // Scrollbar hold timer + fade/width
        if self.scrollbar_hold > 0.0 {
            self.scrollbar_hold = (self.scrollbar_hold - raw_dt).max(0.0);
            if self.scrollbar_hold > 0.0 {
                any_active = true;
            }
        }
        if self.scrollbar_alpha.step(dt, enabled) {
            any_active = true;
        }
        if self.scrollbar_width.step(dt, enabled) {
            any_active = true;
        }

        // Panels (Sidebar & Terminal)
        if self.sidebar_w.step(dt, enabled) {
            any_active = true;
        }
        if self.terminal_h.step(dt, enabled) {
            any_active = true;
        }

        // Tab & Bottom panel sliding indicators
        if self.tab_ind_x.step(dt, enabled) {
            any_active = true;
        }
        if self.tab_ind_w.step(dt, enabled) {
            any_active = true;
        }
        if self.bottom_tab_x.step(dt, enabled) {
            any_active = true;
        }
        if self.bottom_tab_w.step(dt, enabled) {
            any_active = true;
        }

        // Command Palette, Autocomplete, Menus, Find/Replace, Settings category
        if self.palette_open.step(dt, enabled) {
            any_active = true;
        }
        if self.palette_sel_y.step(dt, enabled) {
            any_active = true;
        }
        if self.ac_open.step(dt, enabled) {
            any_active = true;
        }
        if self.ac_sel_y.step(dt, enabled) {
            any_active = true;
        }
        if self.menu_open.step(dt, enabled) {
            any_active = true;
        }
        if self.find_open.step(dt, enabled) {
            any_active = true;
        }
        if self.find_h.step(dt, enabled) {
            any_active = true;
        }
        if self.settings_cat_y.step(dt, enabled) {
            any_active = true;
        }

        // Status bar notification pill
        if self.toast_active {
            if !enabled {
                self.toast_active = false;
            } else {
                self.toast_elapsed += raw_dt;
                if self.toast_elapsed >= 2.01 {
                    self.toast_active = false;
                } else {
                    any_active = true;
                }
            }
        }

        for val in self.smooth_map.values_mut() {
            if val.step(dt, enabled) {
                any_active = true;
            }
        }
        for sp in self.spring_map.values_mut() {
            if sp.step(dt, enabled) {
                any_active = true;
            }
        }

        if let Some(until) = self.continuous_until {
            if enabled && now < until {
                any_active = true;
            } else {
                self.continuous_until = None;
            }
        }

        // Prevent unbounded map growth from transient per-item hover keys.
        if self.smooth_map.len() > DYNAMIC_MAP_PRUNE_THRESHOLD {
            self.smooth_map
                .retain(|_, v| v.is_active() || v.value().abs() > 0.001);
        }
        if self.spring_map.len() > DYNAMIC_MAP_PRUNE_THRESHOLD {
            self.spring_map
                .retain(|_, v| v.is_active() || v.value().abs() > 0.001);
        }

        self.active = any_active;
        self.was_idle = !any_active;
        any_active
    }

    /// Returns the next frame deadline when animating, or `None` when idle (0% CPU).
    pub fn next_frame_deadline(&self, now: Instant) -> Option<Instant> {
        if self.active {
            Some(now + self.frame_interval())
        } else {
            None
        }
    }
}

impl Default for AnimEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_cleanly() {
        let mut s = Spring::new(0.0, SpringConfig::SNAPPY);
        s.set_target(100.0);
        assert!(s.is_active());
        for _ in 0..240 {
            s.step(1.0 / 60.0, true);
        }
        assert!(!s.is_active());
        assert!((s.value() - 100.0).abs() < 0.01);
    }

    #[test]
    fn spring_snaps_when_disabled() {
        let mut s = Spring::new(0.0, SpringConfig::SMOOTH);
        s.set_target(250.0);
        assert!(!s.step(1.0 / 60.0, false));
        assert_eq!(s.value(), 250.0);
    }

    #[test]
    fn tween_reaches_endpoints() {
        let mut tw = Tween::from_to(0.0, 1.0, 0.25, Easing::EaseOutCubic);
        assert!(tw.is_active());
        assert_eq!(tw.value(), 0.0);
        tw.step(0.125, true);
        assert!(tw.value() > 0.5 && tw.value() < 1.0);
        assert!(!tw.step(0.2, true));
        assert_eq!(tw.value(), 1.0);
    }

    #[test]
    fn smooth_value_converges() {
        let mut v = SmoothValue::new(0.0, 18.0);
        v.set_target(1.0);
        for _ in 0..120 {
            v.step(1.0 / 60.0, true);
        }
        assert!(!v.is_active());
        assert_eq!(v.value(), 1.0);
    }

    #[test]
    fn engine_returns_none_deadline_when_idle() {
        let mut eng = AnimEngine::new();
        let now = Instant::now();
        // Skip splash by ticking with animations disabled first
        assert!(!eng.tick(
            now,
            AnimSettings {
                enabled: false,
                ..AnimSettings::default()
            }
        ));
        assert!(!eng.tick(now, AnimSettings::default()));
        assert!(eng.next_frame_deadline(now).is_none());
    }

    #[test]
    fn splash_completes_within_duration() {
        let mut sp = SplashAnim::new();
        assert!(sp.is_active());
        for _ in 0..80 {
            sp.step(1.0 / 60.0, true);
        }
        assert!(!sp.is_active());
        assert_eq!(sp.progress(), 1.0);
    }
}
