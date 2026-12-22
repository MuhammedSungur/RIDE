struct Uniforms {
    viewport: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

struct QuadInstance {
    @location(0) rect: vec4<f32>,         // x, y, w, h in physical pixels
    @location(1) color: vec4<f32>,        // linear RGBA
    @location(2) border_color: vec4<f32>, // linear RGBA
    @location(3) params: vec4<f32>,       // x = corner_radius, y = border_width, z,w = unused
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) radius: f32,
    @location(5) border_width: f32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    inst: QuadInstance,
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
    out.local_pos = unit * inst.rect.zw;
    out.size = inst.rect.zw;
    out.color = inst.color;
    out.border_color = inst.border_color;
    out.radius = inst.params.x;
    out.border_width = inst.params.y;
    return out;
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - r;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let half_size = in.size * 0.5;
    let center_pos = in.local_pos - half_size;
    let r = min(in.radius, min(half_size.x, half_size.y));

    if (r <= 0.01 && in.border_width <= 0.01) {
        return in.color;
    }

    let dist = sd_rounded_box(center_pos, half_size, r);
    let aa = 0.75;
    let outer_alpha = 1.0 - smoothstep(-aa, aa, dist);
    if (outer_alpha <= 0.001) {
        discard;
    }

    var final_color = in.color;
    if (in.border_width > 0.01) {
        let inner_dist = dist + in.border_width;
        let border_mix = smoothstep(-aa, aa, inner_dist);
        final_color = mix(in.color, in.border_color, border_mix);
    }

    return vec4<f32>(final_color.rgb, final_color.a * outer_alpha);
}
