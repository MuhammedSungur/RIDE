/// Orientation of a two-pane editor split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDirection {
    /// Side-by-side split (left pane | right pane).
    Vertical,
    /// Stacked split (top pane / bottom pane).
    Horizontal,
}

/// Rectangular viewport region for an editor pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaneRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PaneRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Returns `true` if point `(px, py)` lies within this rectangle.
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// Per-pane editor view state (active tab index and independent scroll offsets).
#[derive(Debug, Clone, PartialEq)]
pub struct EditorPane {
    pub id: usize,
    pub active_tab: usize,
    pub scroll_y: f32,
    pub scroll_x: f32,
}

impl EditorPane {
    pub fn new(id: usize, active_tab: usize) -> Self {
        Self {
            id,
            active_tab,
            scroll_y: 0.0,
            scroll_x: 0.0,
        }
    }
}

/// Manages single-pane or 2-pane split editor layout.
#[derive(Debug, Clone)]
pub struct SplitLayout {
    panes: Vec<EditorPane>,
    active_pane: usize,
    direction: Option<SplitDirection>,
    split_ratio: f32,
    next_id: usize,
}

impl Default for SplitLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl SplitLayout {
    #[allow(dead_code)]
    pub const MIN_RATIO: f32 = 0.2;
    #[allow(dead_code)]
    pub const MAX_RATIO: f32 = 0.8;

    /// Creates a single-pane layout focused on pane 0 (tab 0).
    pub fn new() -> Self {
        Self {
            panes: vec![EditorPane::new(0, 0)],
            active_pane: 0,
            direction: None,
            split_ratio: 0.5,
            next_id: 1,
        }
    }

    /// Returns `true` when two panes are active.
    pub fn is_split(&self) -> bool {
        self.panes.len() > 1
    }

    /// Returns the active split direction, or `None` in single-pane mode.
    pub fn direction(&self) -> Option<SplitDirection> {
        if self.is_split() {
            self.direction
        } else {
            None
        }
    }

    /// Returns the current split ratio in `0.2..=0.8`.
    #[allow(dead_code)]
    pub fn split_ratio(&self) -> f32 {
        self.split_ratio
    }

    /// Returns the index (`0` or `1`) of the currently focused pane.
    pub fn active_pane_index(&self) -> usize {
        self.active_pane
    }

    /// Returns a shared reference to the currently focused pane.
    pub fn active_pane(&self) -> &EditorPane {
        &self.panes[self.active_pane]
    }

    /// Returns a mutable reference to the currently focused pane.
    pub fn active_pane_mut(&mut self) -> &mut EditorPane {
        &mut self.panes[self.active_pane]
    }

    /// Returns all currently active panes (length 1 or 2).
    pub fn panes(&self) -> &[EditorPane] {
        &self.panes
    }

    /// Splits the editor in `direction` with `initial_tab` in the new pane and focuses it.
    /// If already split, updates the split direction and sets the second pane's tab.
    pub fn split(&mut self, direction: SplitDirection, initial_tab: usize) {
        if self.panes.len() < 2 {
            let id = self.next_id;
            self.next_id += 1;
            self.panes.push(EditorPane::new(id, initial_tab));
            self.direction = Some(direction);
            self.active_pane = 1;
        } else {
            self.direction = Some(direction);
            self.panes[1].active_tab = initial_tab;
            self.active_pane = 1;
        }
    }

    /// Closes the currently focused pane if split, returning `true` if a pane was closed.
    pub fn close_active_pane(&mut self) -> bool {
        if self.panes.len() <= 1 {
            return false;
        }
        self.panes.remove(self.active_pane);
        self.active_pane = 0;
        self.direction = None;
        true
    }

    /// Cycles focus to the next pane.
    pub fn focus_next(&mut self) {
        if self.panes.len() > 1 {
            self.active_pane = (self.active_pane + 1) % self.panes.len();
        }
    }

    /// Focuses the pane at `idx` if valid, returning `true` on success.
    pub fn focus_pane(&mut self, idx: usize) -> bool {
        if idx < self.panes.len() {
            self.active_pane = idx;
            true
        } else {
            false
        }
    }

    /// Sets the split ratio, clamped to `0.2..=0.8`. Ignores NaN values.
    #[allow(dead_code)]
    pub fn set_ratio(&mut self, ratio: f32) {
        if ratio.is_nan() {
            return;
        }
        self.split_ratio = ratio.clamp(Self::MIN_RATIO, Self::MAX_RATIO);
    }

    /// Computes `(pane_index, PaneRect)` pairs covering `total`.
    pub fn compute_rects(&self, total: PaneRect) -> Vec<(usize, PaneRect)> {
        if !self.is_split() {
            return vec![(0, total)];
        }
        match self.direction.unwrap_or(SplitDirection::Vertical) {
            SplitDirection::Vertical => {
                let w0 = (total.w * self.split_ratio).max(0.0);
                let w1 = (total.w - w0).max(0.0);
                vec![
                    (0, PaneRect::new(total.x, total.y, w0, total.h)),
                    (1, PaneRect::new(total.x + w0, total.y, w1, total.h)),
                ]
            }
            SplitDirection::Horizontal => {
                let h0 = (total.h * self.split_ratio).max(0.0);
                let h1 = (total.h - h0).max(0.0);
                vec![
                    (0, PaneRect::new(total.x, total.y, total.w, h0)),
                    (1, PaneRect::new(total.x, total.y + h0, total.w, h1)),
                ]
            }
        }
    }

    /// Hit-tests `(x, y)` against computed pane rectangles in `total`.
    pub fn pane_at_point(&self, total: PaneRect, x: f32, y: f32) -> Option<usize> {
        self.compute_rects(total)
            .into_iter()
            .find(|(_, rect)| rect.contains(x, y))
            .map(|(idx, _)| idx)
    }

    /// Updates each pane's `active_tab` after a tab at `closed_idx` is removed and
    /// `new_tab_count` tabs remain.
    pub fn on_tab_closed(&mut self, closed_idx: usize, new_tab_count: usize) {
        for pane in &mut self.panes {
            if new_tab_count == 0 {
                pane.active_tab = 0;
            } else if pane.active_tab > closed_idx {
                pane.active_tab -= 1;
            } else if pane.active_tab >= new_tab_count {
                pane.active_tab = new_tab_count - 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_single_pane() {
        let layout = SplitLayout::new();
        assert!(!layout.is_split());
        assert_eq!(layout.direction(), None);
        assert_eq!(layout.active_pane_index(), 0);
        assert_eq!(layout.panes().len(), 1);
        assert_eq!(layout.active_pane().active_tab, 0);
    }

    #[test]
    fn split_and_close_active_pane() {
        let mut layout = SplitLayout::new();
        layout.active_pane_mut().active_tab = 2;

        layout.split(SplitDirection::Vertical, 4);
        assert!(layout.is_split());
        assert_eq!(layout.direction(), Some(SplitDirection::Vertical));
        assert_eq!(layout.panes().len(), 2);
        assert_eq!(layout.active_pane_index(), 1);
        assert_eq!(layout.active_pane().active_tab, 4);
        assert_eq!(layout.panes()[0].active_tab, 2);

        // Close pane 1 -> pane 0 remains
        assert!(layout.close_active_pane());
        assert!(!layout.is_split());
        assert_eq!(layout.direction(), None);
        assert_eq!(layout.active_pane_index(), 0);
        assert_eq!(layout.active_pane().active_tab, 2);

        // Closing again in single-pane mode is a no-op
        assert!(!layout.close_active_pane());
        assert_eq!(layout.panes().len(), 1);

        // Split again and close pane 0 -> pane 1 survives
        layout.split(SplitDirection::Horizontal, 5);
        assert!(layout.focus_pane(0));
        assert!(layout.close_active_pane());
        assert_eq!(layout.panes().len(), 1);
        assert_eq!(layout.active_pane().active_tab, 5);
    }

    #[test]
    fn focus_next_and_focus_pane() {
        let mut layout = SplitLayout::new();
        layout.focus_next();
        assert_eq!(layout.active_pane_index(), 0);
        assert!(!layout.focus_pane(1));

        layout.split(SplitDirection::Vertical, 1);
        assert_eq!(layout.active_pane_index(), 1);
        layout.focus_next();
        assert_eq!(layout.active_pane_index(), 0);
        layout.focus_next();
        assert_eq!(layout.active_pane_index(), 1);

        assert!(layout.focus_pane(0));
        assert_eq!(layout.active_pane_index(), 0);
        assert!(!layout.focus_pane(5));
        assert_eq!(layout.active_pane_index(), 0);
    }

    #[test]
    fn compute_rects_and_hit_testing() {
        let total = PaneRect::new(100.0, 50.0, 800.0, 600.0);
        let mut layout = SplitLayout::new();

        let single = layout.compute_rects(total);
        assert_eq!(single, vec![(0, total)]);
        assert_eq!(layout.pane_at_point(total, 200.0, 200.0), Some(0));
        assert_eq!(layout.pane_at_point(total, 50.0, 200.0), None);

        // Vertical split at 0.25 -> left 200px, right 600px
        layout.set_ratio(0.25);
        layout.split(SplitDirection::Vertical, 1);
        let rects = layout.compute_rects(total);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0], (0, PaneRect::new(100.0, 50.0, 200.0, 600.0)));
        assert_eq!(rects[1], (1, PaneRect::new(300.0, 50.0, 600.0, 600.0)));
        assert_eq!(layout.pane_at_point(total, 150.0, 100.0), Some(0));
        assert_eq!(layout.pane_at_point(total, 300.0, 100.0), Some(1));
        assert_eq!(layout.pane_at_point(total, 900.0, 100.0), None);

        // Horizontal split clamped to 0.8
        layout.set_ratio(0.95);
        assert!((layout.split_ratio() - 0.8).abs() < 1e-6);
        layout.set_ratio(0.05);
        assert!((layout.split_ratio() - 0.2).abs() < 1e-6);
        layout.set_ratio(f32::NAN);
        assert!((layout.split_ratio() - 0.2).abs() < 1e-6);

        layout.set_ratio(0.5);
        layout.split(SplitDirection::Horizontal, 2);
        let hrects = layout.compute_rects(total);
        assert_eq!(hrects[0], (0, PaneRect::new(100.0, 50.0, 800.0, 300.0)));
        assert_eq!(hrects[1], (1, PaneRect::new(100.0, 350.0, 800.0, 300.0)));
        assert_eq!(layout.pane_at_point(total, 200.0, 100.0), Some(0));
        assert_eq!(layout.pane_at_point(total, 200.0, 400.0), Some(1));
    }

    #[test]
    fn tab_closed_updates_and_clamps_indices() {
        let mut layout = SplitLayout::new();
        layout.active_pane_mut().active_tab = 1;
        layout.split(SplitDirection::Vertical, 3);

        // Closing tab 0 shifts both panes down by 1 (remaining count = 3)
        layout.on_tab_closed(0, 3);
        assert_eq!(layout.panes()[0].active_tab, 0);
        assert_eq!(layout.panes()[1].active_tab, 2);

        // Closing the last tab (idx 2, remaining count = 2) clamps pane 1 to 1
        layout.on_tab_closed(2, 2);
        assert_eq!(layout.panes()[0].active_tab, 0);
        assert_eq!(layout.panes()[1].active_tab, 1);

        // Closing all tabs resets to 0
        layout.on_tab_closed(0, 0);
        assert_eq!(layout.panes()[0].active_tab, 0);
        assert_eq!(layout.panes()[1].active_tab, 0);
    }
}
