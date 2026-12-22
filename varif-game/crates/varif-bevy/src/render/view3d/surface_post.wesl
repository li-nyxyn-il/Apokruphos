// Outlines on the lit surfaces (Lighting System Spec B1, engine spec §3.4).
//
// Runs on the HDR surface target after MainPass and SurfaceIdPass, and before
// the effects composite, bloom and tonemapping.
// - Where ID == 0 (sky / no surface): writes transparent Void Ink, so the
//   composite can place the sky behind it.
// - Characters and props (ID >= OBJECT_BASE) get a 1 px outline, a darker
//   version of the lit pixel, on the inner side of the nearer surface. A depth
//   edge is a neighbour farther than the surface through this pixel would put
//   it, by more than depth_threshold: inverse depth runs straight across the
//   screen on a plane, so it is continued from the pixel on the other side.
// - Terrain passes through untouched.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct SurfacePostUniform {
    view_from_clip: mat4x4<f32>,
    depth_threshold: f32,
    // Outlines are full to x metres and gone by y.
    fade: vec2<f32>,
    // How much of the lit pixel an outline keeps.
    outline_keep: f32,
    // 1 to draw outlines, 0 for the albedo view.
    outlines: u32,
    // The colour under the sky, linear.
    void_ink: vec4<f32>,
}

@group(0) @binding(0)
var surface_tex: texture_2d<f32>;
@group(0) @binding(1)
var id_tex: texture_2d<u32>;
@group(0) @binding(2)
var depth_tex: texture_depth_2d;
@group(0) @binding(3)
var<uniform> post: SurfacePostUniform;

const OBJECT_BASE: u32 = 256u;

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

// The inverse distance a neighbour would have on the plane through this
// pixel and `o`, the pixel on the neighbour's opposite side. With `o` sky,
// off the screen or another surface, the neighbour is expected at this
// pixel's distance.
fn expected_inverse(id_here: u32, dist_here: f32, o: vec2<i32>, dims: vec2<i32>) -> f32 {
    let w_here = 1.0 / dist_here;
    if any(o < vec2<i32>(0)) || any(o >= dims) {
        return w_here;
    }
    let id_o = textureLoad(id_tex, o, 0).r;
    if id_o == 0u || id_o != id_here {
        return w_here;
    }
    let w_o = 1.0 / linear_distance(textureLoad(depth_tex, o, 0));
    return 2.0 * w_here - w_o;
}

fn is_edge(
    id_here: u32,
    dist_here: f32,
    here: vec2<i32>,
    step: vec2<i32>,
    dims: vec2<i32>,
) -> bool {
    let q = clamp(here + step, vec2<i32>(0), dims - vec2<i32>(1));
    let n_id = textureLoad(id_tex, q, 0).r;
    if n_id == 0u {
        // Inner side of a silhouette against sky.
        return true;
    }
    let n_depth = textureLoad(depth_tex, q, 0);
    let n_dist = linear_distance(n_depth);
    // Depth edge: the neighbour is farther than the surface through here
    // would put it, by more than depth_threshold (in inverse distance, so a
    // flat surface gives the old test: farther by about that share).
    let expected = expected_inverse(id_here, dist_here, here - step, dims);
    if expected - 1.0 / n_dist > post.depth_threshold / dist_here {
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
        return vec4<f32>(post.void_ink.rgb, 0.0);
    }

    let lit = textureLoad(surface_tex, p, 0).rgb;
    if id < OBJECT_BASE || post.outlines == 0u {
        return vec4<f32>(lit, 1.0);
    }

    let dist_here = linear_distance(textureLoad(depth_tex, p, 0));
    let outlined = is_edge(id, dist_here, p, vec2<i32>(-1, 0), dims)
        || is_edge(id, dist_here, p, vec2<i32>(1, 0), dims)
        || is_edge(id, dist_here, p, vec2<i32>(0, -1), dims)
        || is_edge(id, dist_here, p, vec2<i32>(0, 1), dims);
    if !outlined {
        return vec4<f32>(lit, 1.0);
    }
    let gone = clamp((dist_here - post.fade.x) / (post.fade.y - post.fade.x), 0.0, 1.0);
    return vec4<f32>(lit * mix(post.outline_keep, 1.0, gone), 1.0);
}
