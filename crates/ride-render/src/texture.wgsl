struct Uniforms {
    viewport: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

@group(1) @binding(0)
var tex_image: texture_2d<f32>;

@group(1) @binding(1)
var tex_sampler: sampler;

struct ImageInstance {
    @location(0) rect: vec4<f32>,   // x, y, w, h in physical pixels
    @location(1) params: vec4<f32>, // x = corner_radius, y = opacity, z, w = unused
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local_pos: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) radius: f32,
    @location(4) opacity: f32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    inst: ImageInstance,
) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let unit = corners[vid];
    let px = inst.rect.xy + unit * inst.rect.zw;

    let ndc_x = (px.x / uniforms.viewport.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (px.y / uniforms.viewport.y) * 2.0;

    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = unit;
    out.local_pos = unit * inst.rect.zw;
    out.size = inst.rect.zw;
    out.radius = inst.params.x;
    out.opacity = inst.params.y;
    return out;
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - r;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let sampled = textureSample(tex_image, tex_sampler, in.uv);
    var alpha = sampled.a * in.opacity;

    if (in.radius > 0.01) {
        let half_size = in.size * 0.5;
        let center_pos = in.local_pos - half_size;
        let r = min(in.radius, min(half_size.x, half_size.y));
        let dist = sd_rounded_box(center_pos, half_size, r);
        let aa = 0.75;
        let mask = 1.0 - smoothstep(-aa, aa, dist);
        alpha = alpha * mask;
    }

    if (alpha <= 0.001) {
        discard;
    }

    return vec4<f32>(sampled.rgb, alpha);
}
