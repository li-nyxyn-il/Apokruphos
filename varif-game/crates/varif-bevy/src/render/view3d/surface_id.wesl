// Surface ID pass shader (roadmap step 46, spec §1.2 and §3.4).
//
// Writes an unsigned 16-bit object/material ID into PixelVistaTargets.id
// (R16Uint; 0 = sky / no surface). When an entity carries a non-zero
// `object_id`, that overrides the per-vertex material ID packed in color.z.

struct IdViewUniform {
    clip_from_world: mat4x4<f32>,
    // The eye and the wind, for the grass (sway.wesl, put after this file).
    wind: GrassWind,
}

struct IdInstanceUniform {
    world_from_local: mat4x4<f32>,
    object_id: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

@group(0) @binding(0)
var<uniform> view: IdViewUniform;
@group(1) @binding(0)
var<uniform> instance: IdInstanceUniform;

struct VertexIn {
    @location(0) position: vec3<f32>,
@if(HAS_VERTEX_COLOR)
    @location(1) color: vec4<f32>,
@if(GRASS)
    @location(2) blade: vec4<f32>,
}

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) @interpolate(flat) id: u32,
}

@vertex
fn vertex(in: VertexIn) -> VertexOut {
    var out: VertexOut;
@if(GRASS)
    let still = instance.world_from_local * vec4<f32>(in.position, 1.0);
@if(GRASS)
    let world_pos = vec4<f32>(blade_corner(still.xyz, in.blade, view.wind), 1.0);
@if(!GRASS)
    let world_pos = instance.world_from_local * vec4<f32>(in.position, 1.0);
    out.clip_position = view.clip_from_world * world_pos;
    if instance.object_id != 0u {
        out.id = instance.object_id;
    } else {
@if(HAS_VERTEX_COLOR)
        out.id = max(u32(round(in.color.z)), 1u);
@else
        out.id = 1u;
    }
    return out;
}

@fragment
fn fragment(in: VertexOut) -> @location(0) u32 {
    return in.id;
}
