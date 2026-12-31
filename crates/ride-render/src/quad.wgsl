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
    @location(3) params: vec4<f32>,       // x = corner_radius, y = border_width, z = softness/amp, w = effect_mode
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) radius: f32,
    @location(5) border_width: f32,
    @location(6) softness: f32,
    @location(7) mode: f32,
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
    out.softness = inst.params.z;
    out.mode = inst.params.w;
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

    // Mode 4: Anti-aliased GPU wavy diagnostic underline (error / warning)
    if (in.mode > 3.5 && in.mode < 4.5) {
        let wavelength = max(in.border_width, 5.0);
        let amp = max(in.size.y * 0.28, 1.0);
        let stroke = max(in.softness, 1.25);
        let wave_y = in.size.y * 0.5 + sin(in.local_pos.x * (6.2831853 / wavelength)) * amp;
        let d = abs(in.local_pos.y - wave_y);
        let aa = clamp(0.6 * fwidth(d), 0.45, 1.0);
        let alpha = 1.0 - smoothstep(stroke * 0.5 - aa, stroke * 0.5 + aa, d);
        if (alpha <= 0.004) {
            discard;
        }
        return vec4<f32>(in.color.rgb, in.color.a * alpha);
    }

    // Mode 5: Anti-aliased GPU dotted underline (info / hint)
    if (in.mode > 4.5) {
        let step_px = max(in.border_width, 4.0);
        let cell_x = fract(in.local_pos.x / step_px) * step_px - step_px * 0.5;
        let cell_y = in.local_pos.y - in.size.y * 0.5;
        let dot_r = max(in.softness, 1.0);
        let d = length(vec2<f32>(cell_x, cell_y)) - dot_r;
        let aa = clamp(0.6 * fwidth(d), 0.4, 0.9);
        let alpha = 1.0 - smoothstep(-aa, aa, d);
        if (alpha <= 0.004) {
            discard;
        }
        return vec4<f32>(in.color.rgb, in.color.a * alpha);
    }

    // Mode 1: Single-pass Gaussian-approximated SDF drop shadow
    if (in.mode > 0.5 && in.mode < 1.5) {
        let blur = max(in.softness, 2.0);
        let inner_half = max(half_size - vec2<f32>(blur, blur), vec2<f32>(0.0, 0.0));
        let inner_r = min(r, min(inner_half.x, inner_half.y));
        let dist = sd_rounded_box(center_pos, inner_half, inner_r);
        let sigma = blur * 0.42;
        let t = max(dist + sigma * 0.25, 0.0) / max(sigma, 1.0);
        let shadow_alpha = exp(-0.5 * t * t);
        let clip_fade = 1.0 - smoothstep(blur * 0.72, blur, dist);
        let final_a = in.color.a * shadow_alpha * clip_fade;
        if (final_a <= 0.002) {
            discard;
        }
        return vec4<f32>(in.color.rgb, final_a);
    }

    // Fast path for axis-aligned solid rects
    if (r <= 0.01 && in.border_width <= 0.01 && in.softness <= 0.01 && in.mode < 0.5) {
        return in.color;
    }

    // Mode 0 with softness > 0: Feathered SDF edge (tight LED diffuser / subtle highlight)
    if (in.softness > 0.01 && in.mode < 0.5) {
        let inset = min(in.softness, min(half_size.x, half_size.y));
        let inner_half = max(half_size - vec2<f32>(inset, inset), vec2<f32>(0.0, 0.0));
        let inner_r = min(r, min(inner_half.x, inner_half.y));
        let dist = sd_rounded_box(center_pos, inner_half, inner_r);
        let t = clamp(1.0 - dist / max(inset, 0.75), 0.0, 1.0);
        let soft_alpha = t * t * (3.0 - 2.0 * t);
        if (soft_alpha <= 0.001) {
            discard;
        }
        return vec4<f32>(in.color.rgb, in.color.a * soft_alpha);
    }

    // Standard rounded rect + HiDPI-sharp fwidth AA + optional Mode 3 top 1px glass rim
    let dist = sd_rounded_box(center_pos, half_size, r);
    let aa = clamp(0.5 * fwidth(dist), 0.35, 0.85);
    let outer_alpha = 1.0 - smoothstep(-aa, aa, dist);
    if (outer_alpha <= 0.001) {
        discard;
    }

    var final_color = in.color;

    // Mode 3: Subtle 1px inner top specular hairline rim (Zed/Fleet surface depth, zero neon)
    if (in.mode > 2.5 && in.mode < 3.5) {
        let rim_strength = clamp(in.softness, 0.0, 0.20);
        let top_band = 1.0 - smoothstep(0.6, 2.0, in.local_pos.y - in.border_width);
        final_color = vec4<f32>(
            mix(final_color.rgb, vec3<f32>(1.0, 1.0, 1.0), top_band * rim_strength),
            final_color.a
        );
    }

    if (in.border_width > 0.01) {
        let inner_dist = dist + in.border_width;
        let border_mix = smoothstep(-aa, aa, inner_dist);
        final_color = mix(final_color, in.border_color, border_mix);
    }

    return vec4<f32>(final_color.rgb, final_color.a * outer_alpha);
}
