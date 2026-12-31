use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Audio,
    Video,
}

impl MediaKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "IMAGE",
            Self::Audio => "AUDIO",
            Self::Video => "VIDEO",
        }
    }
}

/// Classifies any image, audio, or video file by extension.
pub fn classify_media(path: &Path) -> Option<MediaKind> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())?;

    match ext.as_str() {
        // Photos / Raster & Vector Images / Camera RAW
        "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "webp" | "gif" | "bmp" | "dib" | "ico"
        | "cur" | "tif" | "tiff" | "tga" | "pnm" | "pbm" | "pgm" | "ppm" | "qoi" | "dds"
        | "hdr" | "exr" | "avif" | "heic" | "heif" | "jxl" | "jp2" | "j2k" | "svg" | "svgz"
        | "psd" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" | "pef"
        | "sr2" | "pcx" | "xbm" | "xpm" | "icns" => Some(MediaKind::Image),

        // Audio
        "mp3" | "wav" | "wave" | "flac" | "ogg" | "oga" | "opus" | "aac" | "m4a" | "m4b"
        | "wma" | "aiff" | "aif" | "aifc" | "alac" | "amr" | "ape" | "wv" | "mpc" | "mka"
        | "ac3" | "eac3" | "dts" | "mid" | "midi" | "ra" | "caf" | "spx" | "dsf" | "dff"
        | "au" | "snd" | "mp2" | "mp1" | "tta" | "tak" => Some(MediaKind::Audio),

        // Video
        "mp4" | "m4v" | "mkv" | "webm" | "avi" | "mov" | "qt" | "wmv" | "flv" | "f4v" | "ts"
        | "m2ts" | "mts" | "mpg" | "mpeg" | "mpe" | "mpv" | "m2v" | "3gp" | "3g2" | "ogv"
        | "vob" | "rm" | "rmvb" | "asf" | "divx" | "mxf" | "f4p" | "gifv" | "yuv" | "dv"
        | "nut" | "wtv" => Some(MediaKind::Video),

        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct MediaMetadata {
    pub file_size: u64,
    pub format_label: String,
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub fps: f64,
    pub sample_rate: u32,
    pub channels: u16,
    pub bitrate_kbps: u32,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub has_audio: bool,
    pub title_tag: Option<String>,
    pub artist_tag: Option<String>,
    pub album_tag: Option<String>,
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_time(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "00:00".to_string();
    }
    let total = secs.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

struct AudioEngine {
    _stream: cpal::Stream,
    ring: Arc<Mutex<VecDeque<f32>>>,
    stop_flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    samples_played: Arc<AtomicU64>,
    sample_rate: u32,
    base_time: f64,
    speed: f32,
    ended: Arc<AtomicBool>,
}

impl AudioEngine {
    #[allow(clippy::too_many_arguments)]
    fn start(
        path: &Path,
        start_secs: f64,
        speed: f32,
        playing: Arc<AtomicBool>,
        muted: Arc<AtomicBool>,
        volume_bits: Arc<AtomicU32>,
    ) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "No audio output device found".to_string())?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("Audio config error: {e}"))?;
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels().max(1) as usize;

        let ring: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(
            sample_rate as usize * channels,
        )));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let samples_played = Arc::new(AtomicU64::new(0));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-nostdin"]);
        if start_secs > 0.05 {
            cmd.args(["-ss", &format!("{start_secs:.3}")]);
        }
        cmd.arg("-i").arg(path);
        cmd.args(["-vn"]);
        if (speed - 1.0).abs() > 0.01 {
            cmd.args(["-af", &format!("atempo={:.2}", speed.clamp(0.5, 2.0))]);
        }
        cmd.args([
            "-ac",
            &channels.to_string(),
            "-ar",
            &sample_rate.to_string(),
            "-f",
            "f32le",
            "-",
        ]);
        cmd.stdout(Stdio::piped()).stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn ffmpeg audio decoder: {e}"))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to capture ffmpeg audio stdout".to_string())?;
        *child_slot.lock().unwrap() = Some(child);

        let ring_feeder = Arc::clone(&ring);
        let stop_feeder = Arc::clone(&stop_flag);
        let ended_feeder = Arc::clone(&ended);
        let max_buffered = sample_rate as usize * channels / 2; // ~0.5s buffer

        thread::spawn(move || {
            let mut buf = vec![0u8; 8192];
            loop {
                if stop_feeder.load(Ordering::Relaxed) {
                    break;
                }
                {
                    let len = ring_feeder.lock().unwrap().len();
                    if len >= max_buffered {
                        thread::sleep(Duration::from_millis(12));
                        continue;
                    }
                }
                match stdout.read(&mut buf) {
                    Ok(0) => {
                        ended_feeder.store(true, Ordering::Relaxed);
                        break;
                    }
                    Ok(n) => {
                        let sample_count = n / 4;
                        let mut q = ring_feeder.lock().unwrap();
                        for chunk in buf[..sample_count * 4].chunks_exact(4) {
                            let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                            q.push_back(v);
                        }
                    }
                    Err(_) => {
                        ended_feeder.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            }
        });

        let ring_cb = Arc::clone(&ring);
        let playing_cb = Arc::clone(&playing);
        let muted_cb = Arc::clone(&muted);
        let vol_cb = Arc::clone(&volume_bits);
        let played_cb = Arc::clone(&samples_played);

        let err_fn = |err| eprintln!("RIDE audio stream error: {err}");
        let stream_config: cpal::StreamConfig = supported.clone().into();
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => device
                .build_output_stream(
                    &stream_config,
                    move |data: &mut [f32], _| {
                        fill_audio_f32(
                            data,
                            &ring_cb,
                            &playing_cb,
                            &muted_cb,
                            &vol_cb,
                            &played_cb,
                            channels,
                        );
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| format!("Audio stream error: {e}"))?,
            cpal::SampleFormat::I16 => device
                .build_output_stream(
                    &stream_config,
                    move |data: &mut [i16], _| {
                        let mut tmp = vec![0.0f32; data.len()];
                        fill_audio_f32(
                            &mut tmp,
                            &ring_cb,
                            &playing_cb,
                            &muted_cb,
                            &vol_cb,
                            &played_cb,
                            channels,
                        );
                        for (dst, src) in data.iter_mut().zip(tmp.iter()) {
                            *dst = (src.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        }
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| format!("Audio stream error: {e}"))?,
            cpal::SampleFormat::U16 => device
                .build_output_stream(
                    &stream_config,
                    move |data: &mut [u16], _| {
                        let mut tmp = vec![0.0f32; data.len()];
                        fill_audio_f32(
                            &mut tmp,
                            &ring_cb,
                            &playing_cb,
                            &muted_cb,
                            &vol_cb,
                            &played_cb,
                            channels,
                        );
                        for (dst, src) in data.iter_mut().zip(tmp.iter()) {
                            *dst = ((src.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                        }
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| format!("Audio stream error: {e}"))?,
            other => return Err(format!("Unsupported audio sample format: {other:?}")),
        };

        stream
            .play()
            .map_err(|e| format!("Failed to start audio stream: {e}"))?;

        Ok(Self {
            _stream: stream,
            ring,
            stop_flag,
            child: child_slot,
            samples_played,
            sample_rate,
            base_time: start_secs,
            speed,
            ended,
        })
    }

    fn current_time(&self) -> f64 {
        let frames = self.samples_played.load(Ordering::Relaxed);
        self.base_time + (frames as f64 / self.sample_rate.max(1) as f64) * self.speed as f64
    }

    fn is_finished(&self) -> bool {
        self.ended.load(Ordering::Relaxed) && self.ring.lock().unwrap().is_empty()
    }

    fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.ring.lock().unwrap().clear();
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn fill_audio_f32(
    out: &mut [f32],
    ring: &Arc<Mutex<VecDeque<f32>>>,
    playing: &Arc<AtomicBool>,
    muted: &Arc<AtomicBool>,
    vol_bits: &Arc<AtomicU32>,
    samples_played: &Arc<AtomicU64>,
    channels: usize,
) {
    if !playing.load(Ordering::Relaxed) {
        out.fill(0.0);
        return;
    }
    let gain = if muted.load(Ordering::Relaxed) {
        0.0
    } else {
        f32::from_bits(vol_bits.load(Ordering::Relaxed))
    };
    let mut q = ring.lock().unwrap();
    let mut consumed = 0usize;
    for slot in out.iter_mut() {
        if let Some(s) = q.pop_front() {
            *slot = (s * gain).clamp(-1.0, 1.0);
            consumed += 1;
        } else {
            *slot = 0.0;
        }
    }
    if consumed > 0 {
        samples_played.fetch_add((consumed / channels.max(1)) as u64, Ordering::Relaxed);
    }
}

struct VideoStreamHandle {
    stop_flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl VideoStreamHandle {
    fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for VideoStreamHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct MediaPreview {
    pub id: u64,
    pub path: PathBuf,
    pub kind: MediaKind,
    pub metadata: MediaMetadata,
    pub error: Option<String>,
    pub loading: bool,

    // Image / Video frame state
    pub has_texture: bool,
    pub texture_width: u32,
    pub texture_height: u32,
    pending_frame: Arc<Mutex<Option<DecodedFrame>>>,
    pending_metadata: Arc<Mutex<Option<MediaMetadata>>>,
    pending_waveform: Arc<Mutex<Option<Vec<f32>>>>,
    pending_error: Arc<Mutex<Option<String>>>,

    // Animated image frames (GIF)
    pub anim_frames: Vec<(DecodedFrame, Duration)>,
    pub anim_index: usize,
    pub anim_last_tick: Instant,

    // Image view transform
    pub zoom: f32,
    pub fit_mode: bool,
    pub pan_x: f32,
    pub pan_y: f32,
    pub rotation_quadrants: u8, // 0, 1, 2, 3 (x90 deg CW)
    pub show_checkerboard: bool,

    // Audio / Video playback state
    pub waveform: Vec<f32>,
    playing: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    volume_bits: Arc<AtomicU32>,
    pub looping: bool,
    pub speed: f32,
    pub current_time: f64,
    clock_anchor_time: f64,
    clock_anchor_instant: Option<Instant>,
    audio_engine: Option<AudioEngine>,
    video_stream: Option<VideoStreamHandle>,
    notify_ui: Arc<dyn Fn() + Send + Sync>,
}

static NEXT_MEDIA_ID: AtomicU64 = AtomicU64::new(1);

impl MediaPreview {
    pub fn open(
        path: PathBuf,
        kind: MediaKind,
        notify_ui: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let id = NEXT_MEDIA_ID.fetch_add(1, Ordering::Relaxed);
        let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let ext_label = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| kind.label().to_string());

        let metadata = MediaMetadata {
            file_size,
            format_label: ext_label,
            ..Default::default()
        };

        let pending_frame = Arc::new(Mutex::new(None));
        let pending_metadata = Arc::new(Mutex::new(None));
        let pending_waveform = Arc::new(Mutex::new(None));
        let pending_error = Arc::new(Mutex::new(None));

        let mut preview = Self {
            id,
            path: path.clone(),
            kind,
            metadata,
            error: None,
            loading: true,
            has_texture: false,
            texture_width: 0,
            texture_height: 0,
            pending_frame: Arc::clone(&pending_frame),
            pending_metadata: Arc::clone(&pending_metadata),
            pending_waveform: Arc::clone(&pending_waveform),
            pending_error: Arc::clone(&pending_error),
            anim_frames: Vec::new(),
            anim_index: 0,
            anim_last_tick: Instant::now(),
            zoom: 1.0,
            fit_mode: true,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation_quadrants: 0,
            show_checkerboard: true,
            waveform: Vec::new(),
            playing: Arc::new(AtomicBool::new(false)),
            muted: Arc::new(AtomicBool::new(false)),
            volume_bits: Arc::new(AtomicU32::new(0.85f32.to_bits())),
            looping: false,
            speed: 1.0,
            current_time: 0.0,
            clock_anchor_time: 0.0,
            clock_anchor_instant: None,
            audio_engine: None,
            video_stream: None,
            notify_ui: Arc::clone(&notify_ui),
        };

        match kind {
            MediaKind::Image => {
                // Check for animated GIF first (fast in-memory if small)
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
                {
                    if let Ok(frames) = decode_gif_frames(&path) {
                        if frames.len() > 1 {
                            let first = frames[0].0.clone();
                            preview.metadata.width = first.width;
                            preview.metadata.height = first.height;
                            preview.metadata.format_label =
                                format!("GIF ({} frames)", frames.len());
                            *pending_frame.lock().unwrap() = Some(first);
                            preview.anim_frames = frames;
                            preview.playing.store(true, Ordering::Relaxed);
                            preview.loading = false;
                            (notify_ui)();
                            return preview;
                        }
                    }
                }

                thread::spawn(move || {
                    match decode_any_image(&path) {
                        Ok((frame, fmt)) => {
                            let mut meta = MediaMetadata {
                                file_size,
                                format_label: fmt,
                                width: frame.width,
                                height: frame.height,
                                ..Default::default()
                            };
                            if let Some(probed) = probe_media(&path, file_size) {
                                if probed.width > 0 && probed.height > 0 {
                                    meta.width = probed.width;
                                    meta.height = probed.height;
                                }
                            }
                            *pending_metadata.lock().unwrap() = Some(meta);
                            *pending_frame.lock().unwrap() = Some(frame);
                        }
                        Err(e) => {
                            *pending_error.lock().unwrap() = Some(e);
                        }
                    }
                    (notify_ui)();
                });
            }
            MediaKind::Audio => {
                thread::spawn(move || {
                    let meta = probe_media(&path, file_size).unwrap_or(MediaMetadata {
                        file_size,
                        format_label: "AUDIO".to_string(),
                        has_audio: true,
                        ..Default::default()
                    });
                    *pending_metadata.lock().unwrap() = Some(meta);
                    (notify_ui)();

                    // Extract embedded cover art if available
                    if let Some(cover) = extract_cover_art(&path) {
                        *pending_frame.lock().unwrap() = Some(cover);
                        (notify_ui)();
                    }

                    // Compute waveform peaks
                    let peaks = compute_waveform(&path, 160);
                    *pending_waveform.lock().unwrap() = Some(peaks);
                    (notify_ui)();
                });
            }
            MediaKind::Video => {
                thread::spawn(move || {
                    let meta = probe_media(&path, file_size).unwrap_or(MediaMetadata {
                        file_size,
                        format_label: "VIDEO".to_string(),
                        fps: 30.0,
                        ..Default::default()
                    });
                    let (dw, dh) = scaled_video_dims(meta.width, meta.height, 1440, 900);
                    *pending_metadata.lock().unwrap() = Some(meta);
                    (notify_ui)();

                    // Decode initial preview frame at t=0
                    match decode_video_frame_at(&path, 0.0, dw, dh) {
                        Ok(frame) => {
                            *pending_frame.lock().unwrap() = Some(frame);
                        }
                        Err(e) => {
                            *pending_error.lock().unwrap() = Some(e);
                        }
                    }
                    (notify_ui)();
                });
            }
        }

        preview
    }

    pub fn title(&self) -> String {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Media")
            .to_string()
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_volume(&mut self, v: f32) {
        let clamped = v.clamp(0.0, 1.0);
        self.volume_bits.store(clamped.to_bits(), Ordering::Relaxed);
        if clamped > 0.01 {
            self.muted.store(false, Ordering::Relaxed);
        }
    }

    pub fn toggle_mute(&mut self) {
        let prev = self.muted.load(Ordering::Relaxed);
        self.muted.store(!prev, Ordering::Relaxed);
    }

    pub fn toggle_loop(&mut self) {
        self.looping = !self.looping;
    }

    pub fn cycle_speed(&mut self) {
        let speeds = [0.5f32, 0.75, 1.0, 1.25, 1.5, 2.0];
        let next = speeds
            .iter()
            .copied()
            .find(|&s| s > self.speed + 0.05)
            .unwrap_or(speeds[0]);
        self.speed = next;
        if self.is_playing() && matches!(self.kind, MediaKind::Audio | MediaKind::Video) {
            let pos = self.current_time;
            self.start_playback_at(pos);
        }
    }

    pub fn toggle_play(&mut self) {
        if self.kind == MediaKind::Image {
            if !self.anim_frames.is_empty() {
                let p = self.playing.load(Ordering::Relaxed);
                self.playing.store(!p, Ordering::Relaxed);
                self.anim_last_tick = Instant::now();
            }
            return;
        }
        if self.is_playing() {
            self.pause();
        } else {
            let start_at = if self.metadata.duration_secs > 0.5
                && self.current_time >= self.metadata.duration_secs - 0.15
            {
                0.0
            } else {
                self.current_time
            };
            self.start_playback_at(start_at);
        }
    }

    pub fn pause(&mut self) {
        self.update_playback_clock();
        self.playing.store(false, Ordering::Relaxed);
        self.clock_anchor_instant = None;
        self.stop_streams();
    }

    pub fn seek(&mut self, target_secs: f64) {
        let clamped = if self.metadata.duration_secs > 0.0 {
            target_secs.clamp(0.0, self.metadata.duration_secs)
        } else {
            target_secs.max(0.0)
        };
        let was_playing = self.is_playing();
        self.stop_streams();
        self.current_time = clamped;
        self.clock_anchor_time = clamped;

        if was_playing {
            self.start_playback_at(clamped);
        } else if self.kind == MediaKind::Video {
            // Decode a single frame at the seek position asynchronously
            let path = self.path.clone();
            let (dw, dh) =
                scaled_video_dims(self.metadata.width, self.metadata.height, 1440, 900);
            let pending = Arc::clone(&self.pending_frame);
            let notify = Arc::clone(&self.notify_ui);
            thread::spawn(move || {
                if let Ok(frame) = decode_video_frame_at(&path, clamped, dw, dh) {
                    *pending.lock().unwrap() = Some(frame);
                    (notify)();
                }
            });
        }
    }

    pub fn seek_relative(&mut self, delta_secs: f64) {
        self.seek(self.current_time + delta_secs);
    }

    fn stop_streams(&mut self) {
        if let Some(mut vs) = self.video_stream.take() {
            vs.stop();
        }
        if let Some(mut ae) = self.audio_engine.take() {
            ae.stop();
        }
    }

    fn start_playback_at(&mut self, start_secs: f64) {
        self.stop_streams();
        self.current_time = start_secs;
        self.clock_anchor_time = start_secs;
        self.clock_anchor_instant = Some(Instant::now());
        self.playing.store(true, Ordering::Relaxed);

        let want_audio = self.kind == MediaKind::Audio || self.metadata.has_audio;
        if want_audio {
            match AudioEngine::start(
                &self.path,
                start_secs,
                self.speed,
                Arc::clone(&self.playing),
                Arc::clone(&self.muted),
                Arc::clone(&self.volume_bits),
            ) {
                Ok(ae) => {
                    self.audio_engine = Some(ae);
                }
                Err(e) => {
                    if self.kind == MediaKind::Audio {
                        self.error = Some(e);
                        self.playing.store(false, Ordering::Relaxed);
                        return;
                    }
                }
            }
        }

        if self.kind == MediaKind::Video {
            self.spawn_video_stream(start_secs);
        }
    }

    fn spawn_video_stream(&mut self, start_secs: f64) {
        let (dw, dh) = scaled_video_dims(self.metadata.width, self.metadata.height, 1440, 900);
        let fps = if self.metadata.fps > 1.0 && self.metadata.fps <= 120.0 {
            self.metadata.fps
        } else {
            30.0
        };
        let speed = self.speed;
        let path = self.path.clone();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-nostdin"]);
        if start_secs > 0.05 {
            cmd.args(["-ss", &format!("{start_secs:.3}")]);
        }
        cmd.arg("-i").arg(&path);
        cmd.args([
            "-an",
            "-vf",
            &format!("scale={dw}:{dh}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ]);
        cmd.stdout(Stdio::piped()).stderr(Stdio::null());

        let Ok(mut child) = cmd.spawn() else {
            return;
        };
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            return;
        };
        *child_slot.lock().unwrap() = Some(child);

        let stop_bg = Arc::clone(&stop_flag);
        let pending = Arc::clone(&self.pending_frame);
        let notify = Arc::clone(&self.notify_ui);

        thread::spawn(move || {
            let frame_bytes = (dw as usize) * (dh as usize) * 4;
            let mut frame_buf = vec![0u8; frame_bytes];
            let started = Instant::now();
            let mut frame_idx: u64 = 0;

            loop {
                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                if stdout.read_exact(&mut frame_buf).is_err() {
                    break;
                }
                let target_elapsed = (frame_idx as f64 / fps) / speed as f64;
                frame_idx += 1;

                let now_elapsed = started.elapsed().as_secs_f64();
                if target_elapsed > now_elapsed + 0.004 {
                    let wait = target_elapsed - now_elapsed;
                    let sleep_until = Instant::now() + Duration::from_secs_f64(wait.min(1.0));
                    while Instant::now() < sleep_until {
                        if stop_bg.load(Ordering::Relaxed) {
                            return;
                        }
                        thread::sleep(Duration::from_millis(4));
                    }
                } else if now_elapsed > target_elapsed + 0.12 {
                    // Drop late frame to keep A/V sync tight
                    continue;
                }

                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                *pending.lock().unwrap() = Some(DecodedFrame {
                    width: dw,
                    height: dh,
                    rgba: frame_buf.clone(),
                });
                (notify)();
            }
        });

        self.video_stream = Some(VideoStreamHandle {
            stop_flag,
            child: child_slot,
        });
    }

    fn update_playback_clock(&mut self) {
        if !self.is_playing() {
            return;
        }
        if let Some(ae) = &self.audio_engine {
            self.current_time = ae.current_time();
        } else if let Some(anchor) = self.clock_anchor_instant {
            self.current_time =
                self.clock_anchor_time + anchor.elapsed().as_secs_f64() * self.speed as f64;
        }
        if self.metadata.duration_secs > 0.0 {
            if self.current_time >= self.metadata.duration_secs {
                if self.looping {
                    self.start_playback_at(0.0);
                } else {
                    self.current_time = self.metadata.duration_secs;
                    self.pause();
                }
            }
        } else if let Some(ae) = &self.audio_engine {
            if ae.is_finished() {
                if self.looping {
                    self.start_playback_at(0.0);
                } else {
                    self.pause();
                }
            }
        }
    }

    /// Polls background decoders, advances animated GIFs, updates playback clock,
    /// and returns a newly decoded frame (if any) ready for GPU upload.
    pub fn tick(&mut self) -> Option<DecodedFrame> {
        if let Some(meta) = self.pending_metadata.lock().unwrap().take() {
            self.metadata = meta;
            if self.kind == MediaKind::Audio {
                self.loading = false;
            }
        }
        if let Some(wf) = self.pending_waveform.lock().unwrap().take() {
            self.waveform = wf;
            self.loading = false;
        }
        if let Some(err) = self.pending_error.lock().unwrap().take() {
            self.error = Some(err);
            self.loading = false;
        }

        if self.kind == MediaKind::Image && !self.anim_frames.is_empty() && self.is_playing() {
            let delay = self.anim_frames[self.anim_index].1;
            if self.anim_last_tick.elapsed() >= delay {
                self.anim_index = (self.anim_index + 1) % self.anim_frames.len();
                self.anim_last_tick = Instant::now();
                let f = self.anim_frames[self.anim_index].0.clone();
                self.texture_width = f.width;
                self.texture_height = f.height;
                self.has_texture = true;
                return Some(f);
            }
        }

        if matches!(self.kind, MediaKind::Audio | MediaKind::Video) {
            self.update_playback_clock();
        }

        if let Some(mut frame) = self.pending_frame.lock().unwrap().take() {
            if self.kind == MediaKind::Image && self.rotation_quadrants != 0 {
                frame = rotate_rgba(&frame, self.rotation_quadrants);
            }
            self.texture_width = frame.width;
            self.texture_height = frame.height;
            self.has_texture = true;
            self.loading = false;
            return Some(frame);
        }

        None
    }

    pub fn needs_continuous_ticks(&self) -> bool {
        self.is_playing()
            && (matches!(self.kind, MediaKind::Audio | MediaKind::Video)
                || !self.anim_frames.is_empty())
    }

    pub fn zoom_in(&mut self) {
        self.fit_mode = false;
        self.zoom = (self.zoom * 1.25).clamp(0.1, 16.0);
    }

    pub fn zoom_out(&mut self) {
        self.fit_mode = false;
        self.zoom = (self.zoom / 1.25).clamp(0.1, 16.0);
    }

    pub fn set_actual_size(&mut self) {
        self.fit_mode = false;
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub fn set_fit(&mut self) {
        self.fit_mode = true;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub fn rotate_cw(&mut self) {
        if self.kind != MediaKind::Image {
            return;
        }
        self.rotation_quadrants = (self.rotation_quadrants + 1) % 4;
        self.reload_rotated_image();
    }

    fn reload_rotated_image(&mut self) {
        let path = self.path.clone();
        let pending = Arc::clone(&self.pending_frame);
        let notify = Arc::clone(&self.notify_ui);
        thread::spawn(move || {
            if let Ok((frame, _)) = decode_any_image(&path) {
                *pending.lock().unwrap() = Some(frame);
                (notify)();
            }
        });
    }
}

impl Drop for MediaPreview {
    fn drop(&mut self) {
        self.stop_streams();
    }
}

fn rotate_rgba(frame: &DecodedFrame, quadrants: u8) -> DecodedFrame {
    let w = frame.width as usize;
    let h = frame.height as usize;
    match quadrants % 4 {
        0 => frame.clone(),
        1 => {
            // 90 deg CW: new_w = h, new_h = w
            let mut out = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let nx = h - 1 - y;
                    let ny = x;
                    let src = (y * w + x) * 4;
                    let dst = (ny * h + nx) * 4;
                    out[dst..dst + 4].copy_from_slice(&frame.rgba[src..src + 4]);
                }
            }
            DecodedFrame {
                width: frame.height,
                height: frame.width,
                rgba: out,
            }
        }
        2 => {
            // 180 deg
            let mut out = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let nx = w - 1 - x;
                    let ny = h - 1 - y;
                    let src = (y * w + x) * 4;
                    let dst = (ny * w + nx) * 4;
                    out[dst..dst + 4].copy_from_slice(&frame.rgba[src..src + 4]);
                }
            }
            DecodedFrame {
                width: frame.width,
                height: frame.height,
                rgba: out,
            }
        }
        _ => {
            // 270 deg CW (90 CCW)
            let mut out = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let nx = y;
                    let ny = w - 1 - x;
                    let src = (y * w + x) * 4;
                    let dst = (ny * h + nx) * 4;
                    out[dst..dst + 4].copy_from_slice(&frame.rgba[src..src + 4]);
                }
            }
            DecodedFrame {
                width: frame.height,
                height: frame.width,
                rgba: out,
            }
        }
    }
}

fn clamp_image_to_gpu(img: image::DynamicImage) -> DecodedFrame {
    const MAX_DIM: u32 = 4096;
    let img = if img.width() > MAX_DIM || img.height() > MAX_DIM {
        img.resize(MAX_DIM, MAX_DIM, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    DecodedFrame {
        width,
        height,
        rgba: rgba.into_raw(),
    }
}

fn decode_gif_frames(path: &Path) -> Result<Vec<(DecodedFrame, Duration)>, String> {
    use image::AnimationDecoder;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let decoder =
        image::codecs::gif::GifDecoder::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
    let frames = decoder.into_frames().collect_frames().map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(frames.len().min(300));
    for f in frames.into_iter().take(300) {
        let (num, den) = f.delay().numer_denom_ms();
        let ms = if den == 0 { 100 } else { (num / den).max(20) };
        let rgba = f.into_buffer();
        let (w, h) = rgba.dimensions();
        out.push((
            DecodedFrame {
                width: w,
                height: h,
                rgba: rgba.into_raw(),
            },
            Duration::from_millis(ms as u64),
        ));
    }
    Ok(out)
}

fn decode_any_image(path: &Path) -> Result<(DecodedFrame, String), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let fmt_label = if ext.is_empty() {
        "IMAGE".to_string()
    } else {
        ext.to_ascii_uppercase()
    };

    // 1. SVG / SVGZ via rsvg-convert (crisp vector rasterization), fallback to ImageMagick
    if ext == "svg" || ext == "svgz" {
        if let Ok(out) = Command::new("rsvg-convert")
            .args(["-f", "png", "-w", "1600", "--keep-aspect-ratio"])
            .arg(path)
            .output()
        {
            if out.status.success() && !out.stdout.is_empty() {
                if let Ok(img) = image::load_from_memory(&out.stdout) {
                    return Ok((clamp_image_to_gpu(img), "SVG".to_string()));
                }
            }
        }
        if let Ok(out) = Command::new("magick")
            .args(["-background", "none", "-density", "192"])
            .arg(path)
            .arg("png:-")
            .output()
        {
            if out.status.success() && !out.stdout.is_empty() {
                if let Ok(img) = image::load_from_memory(&out.stdout) {
                    return Ok((clamp_image_to_gpu(img), "SVG".to_string()));
                }
            }
        }
        return Err("Could not rasterize SVG (rsvg-convert / magick failed)".to_string());
    }

    // 2. Fast pure-Rust decode via `image` crate (PNG, JPG, WebP, GIF, BMP, ICO, TIFF, TGA, PNM, QOI, HDR, EXR, DDS)
    if let Ok(img) = image::open(path) {
        return Ok((clamp_image_to_gpu(img), fmt_label));
    }

    // 3. Universal fallback via ffmpeg (HEIC, HEIF, AVIF, JXL, JP2, PSD, RAW, exotic formats)
    if let Ok(out) = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"])
        .output()
    {
        if out.status.success() && !out.stdout.is_empty() {
            if let Ok(img) = image::load_from_memory(&out.stdout) {
                return Ok((clamp_image_to_gpu(img), fmt_label));
            }
        }
    }

    // 4. Secondary universal fallback via ImageMagick (PSD, RAW, CR2, NEF, ARW, DNG, HEIC, JXL, XCF)
    let first_frame_arg = format!("{}[0]", path.display());
    if let Ok(out) = Command::new("magick")
        .arg(&first_frame_arg)
        .arg("png:-")
        .output()
    {
        if out.status.success() && !out.stdout.is_empty() {
            if let Ok(img) = image::load_from_memory(&out.stdout) {
                return Ok((clamp_image_to_gpu(img), fmt_label));
            }
        }
    }

    Err(format!("Unsupported or unreadable image format: {fmt_label}"))
}

fn scaled_video_dims(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (1280, 720);
    }
    let scale = (max_w as f32 / src_w as f32)
        .min(max_h as f32 / src_h as f32)
        .min(1.0);
    let w = ((src_w as f32 * scale) as u32).max(2) & !1;
    let h = ((src_h as f32 * scale) as u32).max(2) & !1;
    (w.max(2), h.max(2))
}

fn decode_video_frame_at(
    path: &Path,
    secs: f64,
    dw: u32,
    dh: u32,
) -> Result<DecodedFrame, String> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    if secs > 0.01 {
        cmd.args(["-ss", &format!("{secs:.3}")]);
    }
    cmd.arg("-i").arg(path);
    cmd.args([
        "-an",
        "-frames:v",
        "1",
        "-vf",
        &format!("scale={dw}:{dh}"),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-",
    ]);
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run ffmpeg: {e}"))?;
    let expected = (dw as usize) * (dh as usize) * 4;
    if !out.status.success() || out.stdout.len() < expected {
        return Err("Failed to decode video frame".to_string());
    }
    Ok(DecodedFrame {
        width: dw,
        height: dh,
        rgba: out.stdout[..expected].to_vec(),
    })
}

fn extract_cover_art(path: &Path) -> Option<DecodedFrame> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-an", "-vcodec", "png", "-frames:v", "1", "-f", "image2pipe", "-"])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let img = image::load_from_memory(&out.stdout).ok()?;
    Some(clamp_image_to_gpu(img))
}

fn compute_waveform(path: &Path, bars: usize) -> Vec<f32> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "4000", "-f", "s16le", "-"])
        .output();
    let Ok(out) = out else {
        return vec![0.25; bars];
    };
    if out.stdout.len() < 4 {
        return vec![0.25; bars];
    }
    let total_samples = out.stdout.len() / 2;
    let chunk_size = (total_samples / bars.max(1)).max(1);
    let mut peaks = Vec::with_capacity(bars);
    let mut max_peak = 0.001f32;

    for i in 0..bars {
        let start = i * chunk_size;
        let end = ((i + 1) * chunk_size).min(total_samples);
        if start >= total_samples {
            peaks.push(0.05);
            continue;
        }
        let mut peak = 0.0f32;
        for s_idx in start..end {
            let b0 = out.stdout[s_idx * 2];
            let b1 = out.stdout[s_idx * 2 + 1];
            let sample = (i16::from_le_bytes([b0, b1]) as f32 / 32768.0).abs();
            if sample > peak {
                peak = sample;
            }
        }
        if peak > max_peak {
            max_peak = peak;
        }
        peaks.push(peak);
    }

    for p in &mut peaks {
        *p = (*p / max_peak).clamp(0.06, 1.0);
    }
    peaks
}

fn parse_fps(raw: &str) -> f64 {
    if let Some((num, den)) = raw.split_once('/') {
        let n: f64 = num.parse().unwrap_or(0.0);
        let d: f64 = den.parse().unwrap_or(1.0);
        if d > 0.0 {
            return n / d;
        }
    }
    raw.parse().unwrap_or(0.0)
}

fn probe_media(path: &Path, file_size: u64) -> Option<MediaMetadata> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let mut meta = MediaMetadata {
        file_size,
        format_label: path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| "MEDIA".to_string()),
        ..Default::default()
    };

    if let Some(fmt) = val.get("format") {
        if let Some(dur) = fmt.get("duration").and_then(|v| v.as_str()) {
            meta.duration_secs = dur.parse().unwrap_or(0.0);
        }
        if let Some(br) = fmt.get("bit_rate").and_then(|v| v.as_str()) {
            meta.bitrate_kbps = (br.parse::<u64>().unwrap_or(0) / 1000) as u32;
        }
        if let Some(tags) = fmt.get("tags").and_then(|v| v.as_object()) {
            for (k, v) in tags {
                let kl = k.to_ascii_lowercase();
                if let Some(s) = v.as_str() {
                    if kl == "title" {
                        meta.title_tag = Some(s.to_string());
                    } else if kl == "artist" || kl == "album_artist" {
                        if meta.artist_tag.is_none() {
                            meta.artist_tag = Some(s.to_string());
                        }
                    } else if kl == "album" {
                        meta.album_tag = Some(s.to_string());
                    }
                }
            }
        }
    }

    if let Some(streams) = val.get("streams").and_then(|v| v.as_array()) {
        for st in streams {
            let codec_type = st.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
            let codec_name = st
                .get("codec_name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_ascii_uppercase());
            if codec_type == "video" && meta.width == 0 {
                // Skip attached_pic (album art) when checking main video stream
                let attached = st
                    .get("disposition")
                    .and_then(|d| d.get("attached_pic"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0)
                    == 1;
                if !attached {
                    meta.width = st.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    meta.height = st.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    meta.video_codec = codec_name;
                    let fps_str = st
                        .get("avg_frame_rate")
                        .and_then(|v| v.as_str())
                        .unwrap_or("0/1");
                    let mut fps = parse_fps(fps_str);
                    if fps <= 0.0 || fps > 240.0 {
                        let r_str = st
                            .get("r_frame_rate")
                            .and_then(|v| v.as_str())
                            .unwrap_or("0/1");
                        fps = parse_fps(r_str);
                    }
                    meta.fps = fps;
                }
            } else if codec_type == "audio" && !meta.has_audio {
                meta.has_audio = true;
                meta.audio_codec = codec_name;
                if let Some(sr) = st.get("sample_rate").and_then(|v| v.as_str()) {
                    meta.sample_rate = sr.parse().unwrap_or(0);
                }
                meta.channels = st.get("channels").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
            }
        }
    }

    Some(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_common_and_exotic_media_formats() {
        for ext in [
            "png", "jpg", "JPEG", "webp", "gif", "bmp", "ico", "tiff", "svg", "heic", "avif",
            "jxl", "psd", "cr2", "dng", "exr", "hdr", "qoi",
        ] {
            let p = PathBuf::from(format!("sample.{ext}"));
            assert_eq!(classify_media(&p), Some(MediaKind::Image), "failed for {ext}");
        }
        for ext in [
            "mp3", "wav", "FLAC", "ogg", "opus", "aac", "m4a", "wma", "aiff", "alac", "amr",
            "ape", "ac3", "dts", "mid", "dsf",
        ] {
            let p = PathBuf::from(format!("sample.{ext}"));
            assert_eq!(classify_media(&p), Some(MediaKind::Audio), "failed for {ext}");
        }
        for ext in [
            "mp4", "MKV", "webm", "avi", "mov", "wmv", "flv", "ts", "m2ts", "mpg", "3gp", "ogv",
            "vob", "mxf",
        ] {
            let p = PathBuf::from(format!("sample.{ext}"));
            assert_eq!(classify_media(&p), Some(MediaKind::Video), "failed for {ext}");
        }
        assert_eq!(classify_media(Path::new("main.rs")), None);
        assert_eq!(classify_media(Path::new("Cargo.toml")), None);
    }

    #[test]
    fn decodes_workspace_raster_and_svg_assets() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let jpg = root.join("assets/ride-logo-concept.jpg");
        if jpg.exists() {
            let (frame, fmt) = decode_any_image(&jpg).expect("jpg decode failed");
            assert_eq!(fmt, "JPG");
            assert!(frame.width > 0 && frame.height > 0);
            assert_eq!(frame.rgba.len(), (frame.width * frame.height * 4) as usize);
        }
        let svg = root.join("assets/ride-logo.svg");
        if svg.exists() {
            let (frame, fmt) = decode_any_image(&svg).expect("svg decode failed");
            assert_eq!(fmt, "SVG");
            assert!(frame.width > 0 && frame.height > 0);
            assert_eq!(frame.rgba.len(), (frame.width * frame.height * 4) as usize);
        }
    }

    #[test]
    fn decodes_generated_audio_waveform_and_video_frame() {
        let tmp_dir = std::env::temp_dir().join("ride_media_tests");
        let _ = std::fs::create_dir_all(&tmp_dir);

        // 1. Synthetic 1s sine wave audio (.mp3)
        let audio_path = tmp_dir.join("test_tone.mp3");
        let audio_gen = Command::new("ffmpeg")
            .args([
                "-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1",
            ])
            .arg(&audio_path)
            .status();
        if audio_gen.is_ok_and(|s| s.success()) {
            let size = std::fs::metadata(&audio_path).unwrap().len();
            let meta = probe_media(&audio_path, size).expect("ffprobe audio failed");
            assert!(meta.has_audio);
            assert!(meta.duration_secs > 0.5);
            let wf = compute_waveform(&audio_path, 64);
            assert_eq!(wf.len(), 64);
            assert!(wf.iter().any(|&v| v > 0.5));
            let _ = std::fs::remove_file(&audio_path);
        }

        // 2. Synthetic 1s test video (.mp4)
        let video_path = tmp_dir.join("test_clip.mp4");
        let video_gen = Command::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=320x240:rate=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(&video_path)
            .status();
        if video_gen.is_ok_and(|s| s.success()) {
            let size = std::fs::metadata(&video_path).unwrap().len();
            let meta = probe_media(&video_path, size).expect("ffprobe video failed");
            assert_eq!(meta.width, 320);
            assert_eq!(meta.height, 240);
            assert!(meta.has_audio);
            assert!(meta.duration_secs > 0.5);
            let frame = decode_video_frame_at(&video_path, 0.2, 320, 240).expect("video frame failed");
            assert_eq!(frame.width, 320);
            assert_eq!(frame.height, 240);
            assert_eq!(frame.rgba.len(), 320 * 240 * 4);
            let _ = std::fs::remove_file(&video_path);
        }
    }
}
