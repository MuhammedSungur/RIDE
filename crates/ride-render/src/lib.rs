use bytemuck::{Pod, Zeroable};
use glyphon::{
    Attrs, Buffer, Cache, Color as GlyphColor, Family, FontSystem, Metrics, Resolution, Shaping,
    SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight, Wrap,
};
use ride_core::Color;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use wgpu::util::DeviceExt;
use winit::window::Window;

const FONT_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf");

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Uniforms {
    viewport: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct QuadInstance {
    pub rect: [f32; 4],
    pub color: [f32; 4],
    pub border_color: [f32; 4],
    pub params: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct ImageInstance {
    rect: [f32; 4],
    params: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
pub struct ImageDraw {
    pub id: u64,
    pub rect: [f32; 4],
    pub clip: [f32; 4],
    pub radius: f32,
    pub opacity: f32,
    pub nearest: bool,
}

#[derive(Clone)]
pub struct TextSpan {
    pub text: String,
    pub color: Color,
    pub bold: bool,
}

#[derive(Clone)]
pub struct TextCommand {
    pub x: f32,
    pub y: f32,
    pub max_w: f32,
    pub max_h: f32,
    pub font_size: f32,
    pub line_height: f32,
    pub ui_sans: bool,
    pub spans: Vec<TextSpan>,
}

impl TextCommand {
    fn cache_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        // Wrap::None is active, so shaping does not depend on max_w/max_h (clipping is done by TextBounds).
        // Excluding max_w/max_h gives 100% cache hit rate during live window & panel resizing!
        self.font_size.to_bits().hash(&mut h);
        self.line_height.to_bits().hash(&mut h);
        self.ui_sans.hash(&mut h);
        self.spans.len().hash(&mut h);
        for s in &self.spans {
            s.text.hash(&mut h);
            s.color.r.hash(&mut h);
            s.color.g.hash(&mut h);
            s.color.b.hash(&mut h);
            s.color.a.hash(&mut h);
            s.bold.hash(&mut h);
        }
        h.finish()
    }
}

#[derive(Default)]
pub struct Layer {
    pub quads: Vec<QuadInstance>,
    pub images: Vec<ImageDraw>,
    pub fg_quads: Vec<QuadInstance>,
    pub texts: Vec<TextCommand>,
}

#[derive(Default)]
pub struct Scene {
    pub clear_color: Option<Color>,
    /// Optional clip rectangle `[x, y, w, h]` in physical pixels applied strictly to `base` layer.
    /// Useful for transparent window reveal animations (e.g. expanding splash card).
    pub base_clip: Option<[f32; 4]>,
    pub base: Layer,
    pub overlay: Layer,
}

impl Scene {
    pub fn new(clear_color: Color) -> Self {
        Self {
            clear_color: Some(clear_color),
            base_clip: None,
            base: Layer::default(),
            overlay: Layer::default(),
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.base.quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [0.0; 4],
        });
    }

    pub fn fg_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.base.fg_quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [0.0; 4],
        });
    }

    pub fn fg_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: Color,
        border_width: f32,
        border_color: Color,
    ) {
        self.base.fg_quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: border_color.to_linear_f32(),
            params: [radius, border_width, 0.0, 0.0],
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn image(
        &mut self,
        id: u64,
        rect: [f32; 4],
        clip: [f32; 4],
        radius: f32,
        opacity: f32,
        nearest: bool,
    ) {
        self.base.images.push(ImageDraw {
            id,
            rect,
            clip,
            radius,
            opacity,
            nearest,
        });
    }

    pub fn rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: Color,
        border_width: f32,
        border_color: Color,
    ) {
        self.base.quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: border_color.to_linear_f32(),
            params: [radius, border_width, 0.0, 0.0],
        });
    }

    pub fn overlay_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: Color,
        border_width: f32,
        border_color: Color,
    ) {
        self.overlay.quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: border_color.to_linear_f32(),
            params: [radius, border_width, 0.0, 0.0],
        });
    }

    pub fn overlay_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.overlay.quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [0.0; 4],
        });
    }

    pub fn overlay_fg_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.overlay.fg_quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [0.0; 4],
        });
    }

    pub fn overlay_fg_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: Color,
        border_width: f32,
        border_color: Color,
    ) {
        self.overlay.fg_quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: border_color.to_linear_f32(),
            params: [radius, border_width, 0.0, 0.0],
        });
    }

    /// Single-pass GPU soft glow / ambient halo on the base layer.
    /// `softness` is the feathered SDF edge width in physical pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn glow_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        softness: f32,
        color: Color,
    ) {
        self.base.quads.push(QuadInstance {
            rect: [x - softness, y - softness, w + softness * 2.0, h + softness * 2.0],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [radius, 0.0, softness, 0.0],
        });
    }

    /// Single-pass GPU soft glow on the base foreground layer (e.g. caret halo, focus bloom).
    #[allow(clippy::too_many_arguments)]
    pub fn fg_glow_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        softness: f32,
        color: Color,
    ) {
        self.base.fg_quads.push(QuadInstance {
            rect: [x - softness, y - softness, w + softness * 2.0, h + softness * 2.0],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [radius, 0.0, softness, 0.0],
        });
    }

    /// Single-pass GPU soft glow / shadow on the overlay layer.
    #[allow(clippy::too_many_arguments)]
    pub fn overlay_glow_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        softness: f32,
        color: Color,
    ) {
        self.overlay.quads.push(QuadInstance {
            rect: [x - softness, y - softness, w + softness * 2.0, h + softness * 2.0],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [radius, 0.0, softness, 0.0],
        });
    }

    /// Multi-layer soft elevation drop shadow for floating modals, menus, popups, and tooltips.
    pub fn overlay_shadow(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, scale: f32) {
        self.overlay_shadow_alpha(x, y, w, h, radius, scale, 1.0);
    }

    /// Single-pass Gaussian SDF drop shadow with animated opacity multiplier (`0.0..=1.0`).
    #[allow(clippy::too_many_arguments)]
    pub fn overlay_shadow_alpha(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        scale: f32,
        opacity: f32,
    ) {
        let op = opacity.clamp(0.0, 1.0);
        if op <= 0.004 {
            return;
        }
        let blur = 16.0 * scale;
        let dy = 6.0 * scale * op;
        let alpha = (118.0 * op).round() as u8;
        self.overlay.quads.push(QuadInstance {
            rect: [x - blur, y - blur * 0.6 + dy, w + blur * 2.0, h + blur * 2.0],
            color: Color::rgba(0, 0, 0, alpha).to_linear_f32(),
            border_color: [0.0; 4],
            params: [radius, 0.0, blur, 1.0],
        });
    }

    /// Rounded rect with a subtle 1px top inner specular hairline rim (`mode = 3.0`).
    #[allow(clippy::too_many_arguments)]
    pub fn overlay_glass_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: Color,
        border_width: f32,
        border_color: Color,
        rim_strength: f32,
    ) {
        self.overlay.quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: border_color.to_linear_f32(),
            params: [radius, border_width, rim_strength, 3.0],
        });
    }

    /// Anti-aliased GPU wavy diagnostic underline (`mode = 4.0`, single quad).
    pub fn squiggle_underline(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        wavelength: f32,
        stroke: f32,
        color: Color,
    ) {
        self.base.quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [0.0, wavelength, stroke, 4.0],
        });
    }

    /// Anti-aliased GPU dotted underline for info/hint diagnostics (`mode = 5.0`, single quad).
    pub fn dotted_underline(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        step_px: f32,
        dot_radius: f32,
        color: Color,
    ) {
        self.base.quads.push(QuadInstance {
            rect: [x, y, w, h],
            color: color.to_linear_f32(),
            border_color: [0.0; 4],
            params: [0.0, step_px, dot_radius, 5.0],
        });
    }

    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        max_w: f32,
        max_h: f32,
        font_size: f32,
        text: impl Into<String>,
        color: Color,
        bold: bool,
    ) {
        self.base.texts.push(TextCommand {
            x,
            y,
            max_w,
            max_h,
            font_size,
            line_height: font_size * 1.4,
            ui_sans: false,
            spans: vec![TextSpan {
                text: text.into(),
                color,
                bold,
            }],
        });
    }

    pub fn ui_text(
        &mut self,
        x: f32,
        y: f32,
        max_w: f32,
        max_h: f32,
        font_size: f32,
        text: impl Into<String>,
        color: Color,
        bold: bool,
    ) {
        self.base.texts.push(TextCommand {
            x,
            y,
            max_w,
            max_h,
            font_size,
            line_height: font_size * 1.35,
            ui_sans: true,
            spans: vec![TextSpan {
                text: text.into(),
                color,
                bold,
            }],
        });
    }

    pub fn overlay_text(
        &mut self,
        x: f32,
        y: f32,
        max_w: f32,
        max_h: f32,
        font_size: f32,
        text: impl Into<String>,
        color: Color,
        bold: bool,
    ) {
        self.overlay.texts.push(TextCommand {
            x,
            y,
            max_w,
            max_h,
            font_size,
            line_height: font_size * 1.4,
            ui_sans: false,
            spans: vec![TextSpan {
                text: text.into(),
                color,
                bold,
            }],
        });
    }

    pub fn overlay_ui_text(
        &mut self,
        x: f32,
        y: f32,
        max_w: f32,
        max_h: f32,
        font_size: f32,
        text: impl Into<String>,
        color: Color,
        bold: bool,
    ) {
        self.overlay.texts.push(TextCommand {
            x,
            y,
            max_w,
            max_h,
            font_size,
            line_height: font_size * 1.35,
            ui_sans: true,
            spans: vec![TextSpan {
                text: text.into(),
                color,
                bold,
            }],
        });
    }

    pub fn rich_text(
        &mut self,
        x: f32,
        y: f32,
        max_w: f32,
        max_h: f32,
        font_size: f32,
        line_height: f32,
        spans: Vec<TextSpan>,
    ) {
        self.base.texts.push(TextCommand {
            x,
            y,
            max_w,
            max_h,
            font_size,
            line_height,
            ui_sans: false,
            spans,
        });
    }
}

struct ReusableQuadBuffer {
    buffer: wgpu::Buffer,
    capacity: usize,
}

impl ReusableQuadBuffer {
    fn new(device: &wgpu::Device, label: &str, capacity: usize) -> Self {
        let cap = capacity.max(64);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (cap * std::mem::size_of::<QuadInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            capacity: cap,
        }
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, label: &str, quads: &[QuadInstance]) {
        if quads.is_empty() {
            return;
        }
        if quads.len() > self.capacity {
            let new_cap = (quads.len() * 2).max(64);
            self.buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (new_cap * std::mem::size_of::<QuadInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.capacity = new_cap;
        }
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(quads));
    }
}

struct CachedBuffer {
    buffer: Buffer,
    last_used_frame: u64,
}

struct GpuTexture {
    texture: wgpu::Texture,
    width: u32,
    height: u32,
    bind_group_linear: wgpu::BindGroup,
    bind_group_nearest: wgpu::BindGroup,
}

pub struct GpuRenderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    quad_pipeline: wgpu::RenderPipeline,
    texture_pipeline: wgpu::RenderPipeline,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    sampler_linear: wgpu::Sampler,
    sampler_nearest: wgpu::Sampler,
    textures: HashMap<u64, GpuTexture>,
    image_instances: wgpu::Buffer,
    image_instance_cap: usize,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    base_quads: ReusableQuadBuffer,
    fg_quads: ReusableQuadBuffer,
    overlay_quads: ReusableQuadBuffer,
    overlay_fg_quads: ReusableQuadBuffer,
    font_system: FontSystem,
    swash_cache: SwashCache,
    viewport: Viewport,
    atlas_base: TextAtlas,
    text_renderer_base: TextRenderer,
    atlas_overlay: TextAtlas,
    text_renderer_overlay: TextRenderer,
    text_cache: HashMap<u64, CachedBuffer>,
    frame_counter: u64,
    pending_resize: Option<(u32, u32)>,
    pub width: u32,
    pub height: u32,
}

impl GpuRenderer {
    pub fn new(window: Arc<Window>) -> Result<Self, String> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..Default::default()
        });

        let surface = instance
            .create_surface(window)
            .map_err(|e| format!("Failed to create wgpu surface: {e}"))?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            }))
        })
        .ok_or_else(|| "No compatible GPU adapter found".to_string())?;

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("RIDE GPU Device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| format!("Failed to request GPU device: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);

        // Fifo locks frame presentation 1:1 to monitor vblank (60/120/144/165Hz)
        // for zero beat-frequency micro-stutter during UI animations.
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else if caps.present_modes.contains(&wgpu::PresentMode::FifoRelaxed) {
            wgpu::PresentMode::FifoRelaxed
        } else {
            caps.present_modes[0]
        };

        let alpha_mode = if caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PreMultiplied)
        {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else if caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PostMultiplied)
        {
            wgpu::CompositeAlphaMode::PostMultiplied
        } else if caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::Inherit)
        {
            wgpu::CompositeAlphaMode::Inherit
        } else {
            caps.alpha_modes[0]
        };

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("RIDE Quad Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("quad.wgsl").into()),
        });

        let uniforms = Uniforms {
            viewport: [width as f32, height as f32],
            _pad: [0.0; 2],
        };
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("RIDE Uniform Buffer"),
            contents: bytemuck::cast_slice(&[uniforms]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("RIDE Uniform Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("RIDE Uniform BindGroup"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("RIDE Quad Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<QuadInstance>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let quad_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("RIDE Quad Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[instance_layout],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let base_quads = ReusableQuadBuffer::new(&device, "Base Quads", 512);
        let fg_quads = ReusableQuadBuffer::new(&device, "Foreground Quads", 128);
        let overlay_quads = ReusableQuadBuffer::new(&device, "Overlay Quads", 128);
        let overlay_fg_quads = ReusableQuadBuffer::new(&device, "Overlay Foreground Quads", 64);

        // Textured image/video pipeline
        let tex_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("RIDE Texture Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("texture.wgsl").into()),
        });

        let texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("RIDE Texture BindGroup Layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let tex_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("RIDE Texture Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout, &texture_bind_group_layout],
            push_constant_ranges: &[],
        });

        let image_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ImageInstance>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let texture_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("RIDE Texture Pipeline"),
            layout: Some(&tex_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &tex_shader,
                entry_point: Some("vs_main"),
                buffers: &[image_instance_layout],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &tex_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let sampler_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("RIDE Linear Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let sampler_nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("RIDE Nearest Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let image_instance_cap = 16usize;
        let image_instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("RIDE Image Instances"),
            size: (image_instance_cap * std::mem::size_of::<ImageInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Load embedded JetBrains Mono plus optional system sans-serif for crisp UI chrome
        let mut font_sources = vec![
            glyphon::fontdb::Source::Binary(Arc::new(FONT_REGULAR)),
            glyphon::fontdb::Source::Binary(Arc::new(FONT_BOLD)),
        ];
        for path in [
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                font_sources.push(glyphon::fontdb::Source::Binary(Arc::new(bytes)));
            }
        }
        let mut font_system = FontSystem::new_with_fonts(font_sources);
        font_system
            .db_mut()
            .set_monospace_family("JetBrainsMonoNL Nerd Font Mono");

        let swash_cache = SwashCache::new();
        let cache = Cache::new(&device);
        let mut viewport = Viewport::new(&device, &cache);
        viewport.update(&queue, Resolution { width, height });

        let mut atlas_base = TextAtlas::new(&device, &queue, &cache, surface_format);
        let text_renderer_base =
            TextRenderer::new(&mut atlas_base, &device, wgpu::MultisampleState::default(), None);

        let mut atlas_overlay = TextAtlas::new(&device, &queue, &cache, surface_format);
        let text_renderer_overlay = TextRenderer::new(
            &mut atlas_overlay,
            &device,
            wgpu::MultisampleState::default(),
            None,
        );

        Ok(Self {
            surface,
            device,
            queue,
            config,
            quad_pipeline,
            texture_pipeline,
            texture_bind_group_layout,
            sampler_linear,
            sampler_nearest,
            textures: HashMap::new(),
            image_instances,
            image_instance_cap,
            uniform_buffer,
            uniform_bind_group,
            base_quads,
            fg_quads,
            overlay_quads,
            overlay_fg_quads,
            font_system,
            swash_cache,
            viewport,
            atlas_base,
            text_renderer_base,
            atlas_overlay,
            text_renderer_overlay,
            text_cache: HashMap::with_capacity(256),
            frame_counter: 0,
            pending_resize: None,
            width,
            height,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.width = width;
        self.height = height;
        self.pending_resize = Some((width, height));
    }

    pub fn upload_texture(&mut self, id: u64, width: u32, height: u32, rgba: &[u8]) {
        if width == 0 || height == 0 {
            return;
        }
        let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        if rgba.len() < expected {
            return;
        }

        let reuse = self
            .textures
            .get(&id)
            .is_some_and(|t| t.width == width && t.height == height);

        if reuse {
            if let Some(entry) = self.textures.get(&id) {
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &entry.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &rgba[..expected],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * width),
                        rows_per_image: Some(height),
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
            return;
        }

        let max_dim = self.device.limits().max_texture_dimension_2d;
        if width > max_dim || height > max_dim {
            return;
        }

        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("RIDE Media Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba[..expected],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group_linear = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("RIDE Media Texture BG Linear"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler_linear),
                },
            ],
        });
        let bind_group_nearest = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("RIDE Media Texture BG Nearest"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler_nearest),
                },
            ],
        });

        self.textures.insert(
            id,
            GpuTexture {
                texture,
                width,
                height,
                bind_group_linear,
                bind_group_nearest,
            },
        );
    }

    pub fn remove_texture(&mut self, id: u64) {
        self.textures.remove(&id);
    }

    fn apply_pending_resize(&mut self) {
        let Some((width, height)) = self.pending_resize.take() else {
            return;
        };
        if self.config.width == width && self.config.height == height {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.viewport
            .update(&self.queue, Resolution { width, height });
        let uniforms = Uniforms {
            viewport: [width as f32, height as f32],
            _pad: [0.0; 2],
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::cast_slice(&[uniforms]));
    }

    fn ensure_cached_buffers(&mut self, cmds: &[TextCommand]) -> Vec<u64> {
        let frame = self.frame_counter;
        let mut keys = Vec::with_capacity(cmds.len());
        for cmd in cmds {
            let key = cmd.cache_key();
            if let Some(entry) = self.text_cache.get_mut(&key) {
                entry.last_used_frame = frame;
            } else {
                let mut buf = Buffer::new(
                    &mut self.font_system,
                    Metrics::new(cmd.font_size, cmd.line_height),
                );
                buf.set_wrap(&mut self.font_system, Wrap::None);
                buf.set_size(&mut self.font_system, None, None);
                let font_family = if cmd.ui_sans {
                    Family::Name("Noto Sans")
                } else {
                    Family::Name("JetBrainsMonoNL Nerd Font Mono")
                };
                let rich_spans: Vec<(&str, Attrs<'_>)> = cmd
                    .spans
                    .iter()
                    .map(|s| {
                        let mut attrs = Attrs::new()
                            .family(font_family)
                            .color(GlyphColor::rgba(s.color.r, s.color.g, s.color.b, s.color.a));
                        if s.bold {
                            attrs = attrs.weight(Weight::BOLD);
                        }
                        (s.text.as_str(), attrs)
                    })
                    .collect();
                buf.set_rich_text(
                    &mut self.font_system,
                    rich_spans,
                    Attrs::new().family(font_family),
                    Shaping::Advanced,
                );
                buf.shape_until_scroll(&mut self.font_system, false);
                self.text_cache.insert(
                    key,
                    CachedBuffer {
                        buffer: buf,
                        last_used_frame: frame,
                    },
                );
            }
            keys.push(key);
        }
        keys
    }

    pub fn render(&mut self, scene: &Scene) -> Result<(), wgpu::SurfaceError> {
        self.frame_counter = self.frame_counter.wrapping_add(1);
        self.apply_pending_resize();

        let frame = self.surface.get_current_texture()?;
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        self.base_quads
            .upload(&self.device, &self.queue, "Base Quads", &scene.base.quads);
        self.fg_quads
            .upload(&self.device, &self.queue, "Foreground Quads", &scene.base.fg_quads);
        self.overlay_quads.upload(
            &self.device,
            &self.queue,
            "Overlay Quads",
            &scene.overlay.quads,
        );
        self.overlay_fg_quads.upload(
            &self.device,
            &self.queue,
            "Overlay Foreground Quads",
            &scene.overlay.fg_quads,
        );

        if !scene.base.images.is_empty() {
            if scene.base.images.len() > self.image_instance_cap {
                let new_cap = (scene.base.images.len() * 2).max(16);
                self.image_instances = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("RIDE Image Instances"),
                    size: (new_cap * std::mem::size_of::<ImageInstance>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.image_instance_cap = new_cap;
            }
            let insts: Vec<ImageInstance> = scene
                .base
                .images
                .iter()
                .map(|img| ImageInstance {
                    rect: img.rect,
                    params: [img.radius, img.opacity, 0.0, 0.0],
                })
                .collect();
            self.queue
                .write_buffer(&self.image_instances, 0, bytemuck::cast_slice(&insts));
        }

        let surf_w = self.config.width;
        let surf_h = self.config.height;
        let base_scissor: Option<(u32, u32, u32, u32)> = scene.base_clip.map(|clip| {
            let cx = (clip[0].max(0.0).floor() as u32).min(surf_w);
            let cy = (clip[1].max(0.0).floor() as u32).min(surf_h);
            let cr = ((clip[0] + clip[2]).max(0.0).ceil() as u32).min(surf_w);
            let cb = ((clip[1] + clip[3]).max(0.0).ceil() as u32).min(surf_h);
            (cx, cy, cr.saturating_sub(cx), cb.saturating_sub(cy))
        });
        let base_visible = base_scissor.is_none_or(|(_, _, cw, ch)| cw > 0 && ch > 0);

        let base_keys = if base_visible {
            self.ensure_cached_buffers(&scene.base.texts)
        } else {
            Vec::new()
        };
        let overlay_keys = self.ensure_cached_buffers(&scene.overlay.texts);

        if base_visible {
            let base_areas: Vec<TextArea<'_>> = scene
                .base
                .texts
                .iter()
                .zip(base_keys.iter())
                .filter_map(|(cmd, key)| {
                    let buf = &self.text_cache.get(key)?.buffer;
                    let mut left = cmd.x as i32;
                    let mut top = cmd.y as i32;
                    let mut right = (cmd.x + cmd.max_w) as i32;
                    let mut bottom = (cmd.y + cmd.max_h) as i32;
                    if let Some((sx, sy, sw, sh)) = base_scissor {
                        left = left.max(sx as i32);
                        top = top.max(sy as i32);
                        right = right.min((sx + sw) as i32);
                        bottom = bottom.min((sy + sh) as i32);
                        if right <= left || bottom <= top {
                            return None;
                        }
                    }
                    Some(TextArea {
                        buffer: buf,
                        left: cmd.x,
                        top: cmd.y,
                        scale: 1.0,
                        bounds: TextBounds {
                            left,
                            top,
                            right,
                            bottom,
                        },
                        default_color: GlyphColor::rgb(230, 233, 240),
                        custom_glyphs: &[],
                    })
                })
                .collect();

            let _ = self.text_renderer_base.prepare(
                &self.device,
                &self.queue,
                &mut self.font_system,
                &mut self.atlas_base,
                &self.viewport,
                base_areas,
                &mut self.swash_cache,
            );
        }

        if !scene.overlay.texts.is_empty() {
            let overlay_areas: Vec<TextArea<'_>> = scene
                .overlay
                .texts
                .iter()
                .zip(overlay_keys.iter())
                .filter_map(|(cmd, key)| {
                    let buf = &self.text_cache.get(key)?.buffer;
                    Some(TextArea {
                        buffer: buf,
                        left: cmd.x,
                        top: cmd.y,
                        scale: 1.0,
                        bounds: TextBounds {
                            left: cmd.x as i32,
                            top: cmd.y as i32,
                            right: (cmd.x + cmd.max_w) as i32,
                            bottom: (cmd.y + cmd.max_h) as i32,
                        },
                        default_color: GlyphColor::rgb(230, 233, 240),
                        custom_glyphs: &[],
                    })
                })
                .collect();

            let _ = self.text_renderer_overlay.prepare(
                &self.device,
                &self.queue,
                &mut self.font_system,
                &mut self.atlas_overlay,
                &self.viewport,
                overlay_areas,
                &mut self.swash_cache,
            );
        }

        let clear = scene
            .clear_color
            .unwrap_or(Color::rgba(13, 15, 20, 255))
            .to_linear_f32();
        let clear_a = clear[3] as f64;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("RIDE Frame Encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("RIDE Main Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0] as f64 * clear_a,
                            g: clear[1] as f64 * clear_a,
                            b: clear[2] as f64 * clear_a,
                            a: clear_a,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            if base_visible {
                if let Some((sx, sy, sw, sh)) = base_scissor {
                    pass.set_scissor_rect(sx, sy, sw, sh);
                }

                if !scene.base.quads.is_empty() {
                    pass.set_pipeline(&self.quad_pipeline);
                    pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    pass.set_vertex_buffer(0, self.base_quads.buffer.slice(..));
                    pass.draw(0..6, 0..scene.base.quads.len() as u32);
                }

                if !scene.base.images.is_empty() {
                    pass.set_pipeline(&self.texture_pipeline);
                    pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    pass.set_vertex_buffer(0, self.image_instances.slice(..));
                    for (idx, img) in scene.base.images.iter().enumerate() {
                        if let Some(tex) = self.textures.get(&img.id) {
                            let mut cx = (img.clip[0].max(0.0) as u32).min(surf_w);
                            let mut cy = (img.clip[1].max(0.0) as u32).min(surf_h);
                            let mut cr = ((img.clip[0] + img.clip[2]).max(0.0) as u32).min(surf_w);
                            let mut cb = ((img.clip[1] + img.clip[3]).max(0.0) as u32).min(surf_h);
                            if let Some((sx, sy, sw, sh)) = base_scissor {
                                cx = cx.max(sx);
                                cy = cy.max(sy);
                                cr = cr.min(sx + sw);
                                cb = cb.min(sy + sh);
                            }
                            let cw = cr.saturating_sub(cx);
                            let ch = cb.saturating_sub(cy);
                            if cw > 0 && ch > 0 {
                                pass.set_scissor_rect(cx, cy, cw, ch);
                                let bg = if img.nearest {
                                    &tex.bind_group_nearest
                                } else {
                                    &tex.bind_group_linear
                                };
                                pass.set_bind_group(1, bg, &[]);
                                pass.draw(0..6, idx as u32..(idx as u32 + 1));
                            }
                        }
                    }
                    if let Some((sx, sy, sw, sh)) = base_scissor {
                        pass.set_scissor_rect(sx, sy, sw, sh);
                    } else {
                        pass.set_scissor_rect(0, 0, surf_w, surf_h);
                    }
                }

                if !scene.base.fg_quads.is_empty() {
                    pass.set_pipeline(&self.quad_pipeline);
                    pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    pass.set_vertex_buffer(0, self.fg_quads.buffer.slice(..));
                    pass.draw(0..6, 0..scene.base.fg_quads.len() as u32);
                }

                let _ = self
                    .text_renderer_base
                    .render(&self.atlas_base, &self.viewport, &mut pass);

                if base_scissor.is_some() {
                    pass.set_scissor_rect(0, 0, surf_w, surf_h);
                }
            }

            if !scene.overlay.quads.is_empty() {
                pass.set_pipeline(&self.quad_pipeline);
                pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                pass.set_vertex_buffer(0, self.overlay_quads.buffer.slice(..));
                pass.draw(0..6, 0..scene.overlay.quads.len() as u32);
            }

            if !scene.overlay.texts.is_empty() {
                let _ = self
                    .text_renderer_overlay
                    .render(&self.atlas_overlay, &self.viewport, &mut pass);
            }

            if !scene.overlay.fg_quads.is_empty() {
                pass.set_pipeline(&self.quad_pipeline);
                pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                pass.set_vertex_buffer(0, self.overlay_fg_quads.buffer.slice(..));
                pass.draw(0..6, 0..scene.overlay.fg_quads.len() as u32);
            }
        }

        self.queue.submit(Some(encoder.finish()));
        frame.present();

        // Periodically evict stale text buffers & trim atlases (never every frame)
        if self.frame_counter % 180 == 0 {
            let cutoff = self.frame_counter.saturating_sub(180);
            self.text_cache.retain(|_, v| v.last_used_frame >= cutoff);
            self.atlas_base.trim();
            self.atlas_overlay.trim();
        }

        Ok(())
    }
}
