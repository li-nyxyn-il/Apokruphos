// Surface LUT and ID+depth outline post-process shader (roadmap step 46,
// spec §1.2, §3.1 and §3.4).
//
// Runs on SURFACE (640x360 + 2px guard) after MainPass and SurfaceIdPass, and
// before any effects composite (step 48).
// - Where ID == 0 (sky / no surface): skips quantisation and outlines, writing
//   transparent Void Ink so effects composite can place the sky behind it and
//   SURFACE captures ignore non-surface pixels.
// - Where ID != 0: quantises the pixel through the active LightMode's 64^3
//   OKLab palette LUT, then checks 4-connected neighbours for ID edges and
//   linear depth edges (> depth_threshold of distance) on the inner side of
//   the nearer surface. Outlines use 2 ramp steps darker under 200 m, haze
//   steps between 200 m and 5 km, and none past 5 km. Every non-sky pixel
//   leaves this pass as an exact palette swatch from `swatch_tex`.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct SurfacePostUniform {
    view_from_clip: mat4x4<f32>,
    depth_threshold: f32,
    haze_distance: f32,
    haze_far_distance: f32,
    fade_distance: f32,
    haze_near_index: u32,
    haze_far_index: u32,
    sky_index: u32,
    _pad: u32,
}

@group(0) @binding(0)
var surface_tex: texture_2d<f32>;
@group(0) @binding(1)
var id_tex: texture_2d<u32>;
@group(0) @binding(2)
var depth_tex: texture_depth_2d;
@group(0) @binding(3)
var lut_tex: texture_2d<u32>;
@group(0) @binding(4)
var swatch_tex: texture_2d<f32>;
@group(0) @binding(5)
var outline_shift_tex: texture_2d<u32>;
@group(0) @binding(6)
var<uniform> post: SurfacePostUniform;

fn linear_to_srgb_channel(c: f32) -> f32 {
    let clamped = clamp(c, 0.0, 1.0);
    if clamped <= 0.0031308 {
        return clamped * 12.92;
    }
    return 1.055 * pow(clamped, 1.0 / 2.4) - 0.055;
}

fn linear_distance(ndc_depth: f32) -> f32 {
    if ndc_depth <= 1e-7 {
        return 1e9;
    }
    let view_pos = post.view_from_clip * vec4<f32>(0.0, 0.0, ndc_depth, 1.0);
    if abs(view_pos.w) <= 1e-7 {
        return 1e9;
    }
    return max(-view_pos.z / view_pos.w, 0.0);
}

fn lut_lookup(linear_rgb: vec3<f32>) -> u32 {
    let srgb = vec3<f32>(
        linear_to_srgb_channel(linear_rgb.r),
        linear_to_srgb_channel(linear_rgb.g),
        linear_to_srgb_channel(linear_rgb.b),
    );
    let srgb_u8 = vec3<u32>(clamp(round(srgb * 255.0), vec3<f32>(0.0), vec3<f32>(255.0)));
    let bin = (srgb_u8 * 63u + vec3<u32>(127u)) / 255u;
    let lx = (bin.b % 8u) * 64u + bin.r;
    let ly = (bin.b / 8u) * 64u + bin.g;
    return textureLoad(lut_tex, vec2<i32>(i32(lx), i32(ly)), 0).r;
}

fn is_edge(
    id_here: u32,
    dist_here: f32,
    neighbour: vec2<i32>,
    dims: vec2<i32>,
) -> bool {
    let q = clamp(neighbour, vec2<i32>(0), dims - vec2<i32>(1));
    let n_id = textureLoad(id_tex, q, 0).r;
    if n_id == 0u {
        // Inner side of a silhouette against sky.
        return true;
    }
    let n_depth = textureLoad(depth_tex, q, 0);
    let n_dist = linear_distance(n_depth);
    // Depth edge: neighbour is farther by more than depth_threshold of distance.
    if (n_dist - dist_here) > dist_here * post.depth_threshold {
        return true;
    }
    // ID edge: draw 1 px on the nearer surface, or on the higher-ID side when coplanar.
    if n_id != id_here {
        let eps = dist_here * 0.001;
        if dist_here + eps < n_dist {
            return true;
        }
        if abs(dist_here - n_dist) <= eps && id_here > n_id {
            return true;
        }
    }
    return false;
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(surface_tex));
    let p = clamp(vec2<i32>(in.position.xy), vec2<i32>(0), dims - vec2<i32>(1));

    let id = textureLoad(id_tex, p, 0).r;
    if id == 0u {
        let sky = textureLoad(swatch_tex, vec2<i32>(i32(post.sky_index), 0), 0).rgb;
        return vec4<f32>(sky, 0.0);
    }

    let linear_rgb = textureLoad(surface_tex, p, 0).rgb;
    var palette_idx = lut_lookup(linear_rgb);

    let depth_here = textureLoad(depth_tex, p, 0);
    let dist_here = linear_distance(depth_here);

    if dist_here < post.fade_distance {
        let outlined = is_edge(id, dist_here, p + vec2<i32>(-1, 0), dims)
            || is_edge(id, dist_here, p + vec2<i32>(1, 0), dims)
            || is_edge(id, dist_here, p + vec2<i32>(0, -1), dims)
            || is_edge(id, dist_here, p + vec2<i32>(0, 1), dims);
        if outlined {
            if dist_here < post.haze_distance {
                palette_idx = textureLoad(outline_shift_tex, vec2<i32>(i32(palette_idx), 0), 0).r;
            } else if dist_here < post.haze_far_distance {
                palette_idx = post.haze_near_index;
            } else {
                palette_idx = post.haze_far_index;
            }
        }
    }

    let swatch = textureLoad(swatch_tex, vec2<i32>(i32(palette_idx), 0), 0).rgb;
    return vec4<f32>(swatch, 1.0);
}
