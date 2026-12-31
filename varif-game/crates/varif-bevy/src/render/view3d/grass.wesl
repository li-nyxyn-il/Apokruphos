// The grass's corners, for the depth before the colours and for the colours
// (meadow.rs). surface.wesl colours it as it does all the ground. What moves a
// blade is in sway.wesl, which is put after this file.

import bevy_pbr::render::mesh_functions::{get_world_from_local, mesh_position_local_to_world};
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::forward_io::VertexOutput;

@group(constants::MATERIAL_BIND_GROUP) @binding(108)
var<uniform> wind: GrassWind;

struct Corner {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) blade: vec4<f32>,
    @location(2) color: vec4<f32>,
}

// The depth pass sets a blade back by this share of its distance, a millimetre
// at 50 metres, so that no rounding hides its colours behind its own depth.
@if(PREPASS_PIPELINE)
const SET_BACK: f32 = 0.99998;

@if(PREPASS_PIPELINE)
struct DepthOnly {
    @builtin(position) position: vec4<f32>,
}

@if(PREPASS_PIPELINE)
@vertex
fn vertex(in: Corner) -> DepthOnly {
    let still = mesh_position_local_to_world(
        get_world_from_local(in.instance_index), vec4<f32>(in.position, 1.0));
    var out: DepthOnly;
    out.position = position_world_to_clip(blade_corner(still.xyz, in.blade, wind));
    // The depth is reversed: less is farther.
    out.position.z *= SET_BACK;
    return out;
}

@if(!PREPASS_PIPELINE)
@vertex
fn vertex(in: Corner) -> VertexOutput {
    let still = mesh_position_local_to_world(
        get_world_from_local(in.instance_index), vec4<f32>(in.position, 1.0));
    var out: VertexOutput;
    out.world_position = vec4<f32>(blade_corner(still.xyz, in.blade, wind), 1.0);
    out.position = position_world_to_clip(out.world_position.xyz);
    // Lit as the ground under it is, so it does not flicker light and dark.
    out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
@if(VERTEX_COLORS)
    out.color = in.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = in.instance_index;
    return out;
}
