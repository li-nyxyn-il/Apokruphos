// The palette pixel base under Bevy's lighting (Lighting System Spec B1;
// Terrain & Biome Texture Pipeline, Palette v2.5).
//
// `PixelBase` extends Bevy's StandardMaterial. Each vertex carries its palette
// ramp, base step, surface material id and packed
// (flags | (tex_layer << 8) | (material << 16)) in vertex colour (r = ramp, g = base_step, b = material_id, a = packed_w).
//
// When `tex_layer > 0` (1-based index into the 2D texture arrays), the shader
// computes floating-origin-anchored world-space UVs (horizontal on ground tops,
// face-projected down cliffs and walls), builds a tangent frame from world
// axes, and samples the sRGB albedo, OpenGL +Y normal and greyscale roughness
// (clamped to >= 0.35), plus subtle world-space macro variation. Close up, a
// texel is a flat palette colour with an edge about a canvas pixel wide; where a
// pixel covers several texels it is their average, from the mipmaps, so that
// the ground does not flicker as the view moves. From 14 m to 45 m the sampled
// albedo blends toward the surface's flat palette swatch and the tangent-space
// normal toward (0, 0, 1). When `tex_layer == 0` (or no textures
// are active), it falls back to the flat palette swatch and world-anchored
// ramp noise.
//
// A triangle can hold a second ground (`with_under` in surface/mod.rs), which
// takes the first one's place texel by world texel in an ordered pattern
// (dither.wesl): a shore, a biome's border, rock on a slope, the strata of a
// cliff, or the deep of the water. A tinted texture keeps its light and dark and
// takes its ground's palette colour. Bevy's PBR lighting stays layered on top (D12/D19).

import bevy_pbr::render::forward_io::{FragmentOutput, VertexOutput};
import bevy_pbr::render::pbr_fragment::pbr_input_from_standard_material;
import bevy_pbr::render::pbr_lighting::{EnvBRDFApprox, F_AB};
import bevy_pbr::render::pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing};

struct PixelBaseUniform {
    // xyz = normalised direction toward the sun; w unused.
    sun_dir: vec4<f32>,
    // Floating origin offset in world texels (x east, y south).
    origin_texels: vec2<i32>,
    texels_per_metre: f32,
    // VIEW_ALBEDO, or 0.
    flags: u32,
    // Water glints (step 61): x = a texel's chance in 256 a step, y = the
    // 12 fps step; z, w unused.
    glint: vec4<u32>,
    // xyz = the camera's position in the view's floating-origin metres.
    eye: vec4<f32>,
    // The roughness, metallic and reflectance of each kind of surface, then
    // of each material.
    finishes: array<vec4<f32>, 17>,
    // The cloud deck's shadows (step H1). xy: added to a texel from the
    // view's origin, the deck's texel its light comes through; z: its seed's
    // bits.
    cloud_at: vec4<i32>,
    // xyz: where the deck's three tones begin; w: 1 when it casts shadows.
    cloud_edges: vec4<f32>,
    // Terrain texture parameters: x = macro_strength, y = min_roughness (0.35),
    // z = active texture layer count (0 in fallback mode), w unused.
    tex_params: vec4<f32>,
    // Per-layer tile_size_m (metres per 128x128 tile), packed 4 per vec4.
    tile_sizes: array<vec4<f32>, 16>,
    // The woods painted on the far terrain. x, y: how far off they begin to
    // show and are all there; z: the angle a canvas pixel covers, in radians.
    woods: vec4<f32>,
    // What metal mirrors: the sky overhead, the sky at the horizon and the
    // ground, each less the flat ambient light it stands in for.
    mirrored: array<vec4<f32>, 3>,
    // Water: x, y: how deep it is when it begins to hide its bed and when it
    // has; z: 1 when it is solid, in bands of colour; w unused.
    water: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> surface: PixelBaseUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var ramp_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var albedo_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var albedo_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var normal_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105)
var normal_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(106)
var roughness_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(107)
var roughness_sampler: sampler;

// The debug view of the base colour alone.
const VIEW_ALBEDO: u32 = 1u;

const FLAG_GROUND_NOISE: u32 = 1u;
const FLAG_SHADE_STEP: u32 = 2u;
// A model made in Blender: its colours, finish and glow are its own
// textures', not the palette's ramps and the finishes.
const FLAG_OWN_LOOK: u32 = 8u;
// The texture, or that of the ground under, takes its palette colour.
const FLAG_TINT: u32 = 4u;
const FLAG_TINT_UNDER: u32 = 16u;
// Bare rock, its second colour in level strata.
const FLAG_STRATA: u32 = 32u;
// Water with no bed under it: it hides all there is.
const FLAG_SOLID: u32 = 64u;
// Where a vertex's second ground is packed beside its ramp: its place in the
// ramp texture, from 1, and its texture layer.
const UNDER_SHIFT: u32 = 6u;
const UNDER_LAYER_SHIFT: u32 = 14u;
// The strata: how thick the thin and the thick beds are, in metres, how much of
// each is the accent, and how far they wave. PLACEHOLDERs.
const BEDS: vec2<f32> = vec2<f32>(1.5, 14.0);
const BED_SHARE: vec2<f32> = vec2<f32>(0.12, 0.10);
const BED_WAVE: f32 = 1.5;
// How far up the zenith's colour is reached: the sine of SKY_TOP in
// effects.wesl.
const MIRROR_TOP: f32 = 0.8660254;

// How far either side of the far horizon's edge its shadow fades, as the sun
// clearance's tangent: a little more than the sun is wide. PLACEHOLDER.
const FAR_SHADOW_EDGE: f32 = 0.012;

// The painted woods. PLACEHOLDERs.
// The fewest canvas pixels between two corners of their pattern: less, and it
// would shimmer as the view moves.
const WOODS_PIXELS: f32 = 2.0;
// Ground seen edge on squeezes the pattern: its corners are set this many times
// as far apart at most to make up for it, and where they still stand nearer
// than these many canvas pixels, it fades into the even tone of a wood too far
// off to tell its trees apart.
const WOODS_STRETCH: f32 = 1.3;
const WOODS_BLUR: vec2<f32> = vec2<f32>(0.25, 0.8);
// The pattern's finest and coarsest corners, as powers of two of a world texel:
// 4 m, about a tree, and 16 km.
const WOODS_FINEST: f32 = 4.0;
const WOODS_COARSEST: f32 = 16.0;
// How many times as thick as they grow the woods are painted where they begin
// and at their farthest, so that they carry on from the drawn trees, which are
// never thinner than a pixel, and a slope of scattered ones still reads as
// wooded, and how many times as far as they begin the farthest is.
const WOODS_GAIN: vec2<f32> = vec2<f32>(2.0, 4.0);
const WOODS_GAIN_BY: f32 = 4.0;
// How hard the edge between trees and ground is.
const WOODS_EDGE: f32 = 3.0;
const WOODS_SEED: u32 = 0x7a3e91u;
// The ramp texture's width.
const RAMP_STEPS: u32 = 5u;

// Water (step 61, spec §4.2): the surface id of water, how close to the
// surface the eye's ray must be to see the sky in it, how far glints reach,
// and the sun's glitter path. PLACEHOLDERs, mirrored in surface.rs.
const WATER_ID: u32 = 8u;
const GRAZING_SIN: vec2<f32> = vec2<f32>(0.35, 0.05);
const GRAZING_MOST: f32 = 0.5;
const GLINT_REACH: f32 = 150.0;
const GLITTER_COS: f32 = 0.9;
const GLITTER_BOOST: u32 = 8u;

// Distance calm-down for textured terrain: none inside CALM_NEAR_M, then
// smoothstep up to CALM_STRENGTH at CALM_FAR_M. PLACEHOLDERs, mirrored in
// surface.rs.
const CALM_NEAR_M: f32 = 14.0;
const CALM_FAR_M: f32 = 45.0;
const CALM_STRENGTH: f32 = 0.65;

// How many canvas pixels wide the ground's textures are averaged over. At 1 a
// texel's edge is as sharp as can be without stepping from pixel to pixel; more
// is softer and flickers less. PLACEHOLDER.
const TEXTURE_SOFTNESS: f32 = 1.5;

// The rows of `finishes`, mirrored in surface.rs. The terrain's surface ids,
// 1 to 8, are the first rows; its skirt, 9, is cliff.
const SKIRT_ID: u32 = 9u;
const CLIFF_ROW: u32 = 1u;
const OBJECT_BASE: u32 = 256u;
const OBJECT_ROW: u32 = 8u;
const BUILDING_BASE: u32 = 1024u;
const BUILDING_ROW: u32 = 9u;
const PROP_BASE: u32 = 65024u;
const PROP_ROW: u32 = 10u;
// The first material's row. A vertex's material counts from 1; 0 is none.
const MATERIAL_ROW: u32 = 11u;
const MATERIAL_COUNT: u32 = 6u;

fn finish_row(surface_id: u32) -> u32 {
    if surface_id >= PROP_BASE {
        return PROP_ROW;
    }
    if surface_id >= BUILDING_BASE {
        return BUILDING_ROW;
    }
    if surface_id >= OBJECT_BASE {
        return OBJECT_ROW;
    }
    if surface_id == SKIRT_ID {
        return CLIFF_ROW;
    }
    return clamp(surface_id, 1u, WATER_ID) - 1u;
}

fn tile_size_for(layer: u32) -> f32 {
    let row = surface.tile_sizes[min(layer >> 2u, 15u)];
    let lane = layer & 3u;
    if lane == 0u {
        return row.x;
    }
    if lane == 1u {
        return row.y;
    }
    if lane == 2u {
        return row.z;
    }
    return row.w;
}

fn hash_u32(v_in: u32) -> u32 {
    var v = v_in;
    v = (v ^ (v >> 16u)) * 0x7feb352du;
    v = (v ^ (v >> 15u)) * 0x846ca68bu;
    return v ^ (v >> 16u);
}

fn texel_noise_shift(tx: i32, ty: i32, tz: i32) -> i32 {
    let fine_seed = (bitcast<u32>(tx) * 0x9e3779b1u)
        ^ (bitcast<u32>(ty) * 0x85ebca77u)
        ^ (bitcast<u32>(tz) * 0xc2b2ae3du);
    let coarse_seed = (bitcast<u32>(tx >> 2u) * 0x27d4eb2fu)
        ^ (bitcast<u32>(ty >> 2u) * 0x165667b1u)
        ^ (bitcast<u32>(tz >> 2u) * 0x9e3779b9u);
    let h_fine = hash_u32(fine_seed) & 0xffu;
    let h_coarse = hash_u32(coarse_seed) & 0xffu;
    if h_coarse < 36u && h_fine < 150u {
        return -1;
    }
    if h_coarse > 224u && h_fine > 110u {
        return 1;
    }
    if h_fine < 14u {
        return -1;
    }
    if h_fine > 246u {
        return 1;
    }
    return 0;
}

// True when water texel (tx, tz) glints at `step`, at `chance` in 256.
fn water_glint(tx: i32, tz: i32, step: u32, chance: u32) -> bool {
    let h = hash_u32(
        (bitcast<u32>(tx) * 0x9e3779b1u) ^ (bitcast<u32>(tz) * 0xc2b2ae3du) ^ (step * 0x27d4eb2fu),
    ) & 0xffu;
    return h < chance;
}

// --- Clouds (step H1): mirrored in clouds.rs. ---

fn cloud_corner(x: i32, z: i32, seed: u32) -> f32 {
    let h = hash_u32((bitcast<u32>(x) * 0x9e3779b1u) ^ (bitcast<u32>(z) * 0xc2b2ae3du) ^ seed);
    return f32(h & 0xffffu) / 65535.0;
}

fn cloud_octave(at: vec2<i32>, shift: u32, seed: u32) -> f32 {
    let cell = at >> vec2<u32>(shift);
    let part = vec2<f32>(at - (cell << vec2<u32>(shift))) / f32(1u << shift);
    let t = part * part * (vec2<f32>(3.0) - 2.0 * part);
    let a = mix(cloud_corner(cell.x, cell.y, seed), cloud_corner(cell.x + 1, cell.y, seed), t.x);
    let b = mix(
        cloud_corner(cell.x, cell.y + 1, seed),
        cloud_corner(cell.x + 1, cell.y + 1, seed),
        t.x,
    );
    return mix(a, b, t.y);
}

// How thick the deck is at its texel `at`, 0 to 1.
fn cloud_noise(at: vec2<i32>, seed: u32) -> f32 {
    return cloud_octave(at, 12u, seed) * 0.45
        + cloud_octave(at, 11u, seed ^ 0x51u) * 0.3
        + cloud_octave(at, 10u, seed ^ 0xa2u) * 0.15
        + cloud_octave(at, 9u, seed ^ 0xf3u) * 0.1;
}

// How many of `edges` the deck is past at `at`: 0 is open sky.
fn cloud_level(at: vec2<i32>, seed: u32, edges: vec3<f32>) -> u32 {
    let n = cloud_noise(at, seed);
    return u32(n >= edges.x) + u32(n >= edges.y) + u32(n >= edges.z);
}

// --- End of clouds. ---

// How far a textured fragment calms toward its flat swatch and a +Z normal.
fn distance_calm(world_pos: vec3<f32>) -> f32 {
    let dist = length(surface.eye.xyz - world_pos);
    return smoothstep(CALM_NEAR_M, CALM_FAR_M, dist) * CALM_STRENGTH;
}

// Low-frequency world-anchored variation in [-1, 1] to hide tiling repetition.
fn macro_variation(world_pos: vec3<f32>) -> f32 {
    let at = vec2<i32>(floor(world_pos.xz * surface.texels_per_metre)) + surface.origin_texels;
    let broad = cloud_octave(at, 7u, 0x51a7c3u);
    let mid = cloud_octave(at, 5u, 0x9b3e17u);
    return (broad * 0.65 + mid * 0.35) * 2.0 - 1.0;
}

// Where to read a linear sampler for `uv` so that each texel is one colour up to
// its edge, and the edge as wide as `ddx` and `ddy` reach. Where they reach over
// a whole texel, it is `uv` itself.
fn sharp_texels(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, side: f32) -> vec2<f32> {
    let at = uv * side;
    let pixel = clamp((abs(ddx) + abs(ddy)) * side, vec2<f32>(1e-4), vec2<f32>(1.0));
    let edge = round(at);
    return (edge + clamp((at - edge) / pixel, vec2<f32>(-0.5), vec2<f32>(0.5))) / side;
}

struct SurfaceFrame {
    uv: vec2<f32>,
    // How far `uv` changes from one canvas pixel to the next, across and down.
    ddx: vec2<f32>,
    ddy: vec2<f32>,
    tangent: vec3<f32>,
    bitangent: vec3<f32>,
}

// World-space UVs anchored to floating-origin texels, plus an orthonormal
// OpenGL-convention (+Y up) tangent frame derived from world axes. `across` and
// `down` are how far `world_pos` moves from one canvas pixel to the next.
fn surface_frame(
    world_pos: vec3<f32>,
    across: vec3<f32>,
    down: vec3<f32>,
    normal: vec3<f32>,
    tile_size: f32,
) -> SurfaceFrame {
    let tpm = max(surface.texels_per_metre, 1e-4);
    let origin_m = vec2<f32>(surface.origin_texels) / tpm;
    // Wrap origin offset by tile_size so f32 stays precise far from the world origin.
    let origin_phase = origin_m - floor(origin_m / tile_size) * tile_size;
    let abs_n = abs(normal);

    var frame: SurfaceFrame;
    if abs_n.y >= 0.5 {
        // Ground / horizontal-ish top face: tile across XZ.
        frame.uv = (world_pos.xz + origin_phase) / tile_size;
        frame.ddx = across.xz / tile_size;
        frame.ddy = down.xz / tile_size;
        let t_raw = vec3<f32>(1.0, 0.0, 0.0) - normal * normal.x;
        let t_len = length(t_raw);
        frame.tangent = select(vec3<f32>(1.0, 0.0, 0.0), t_raw / t_len, t_len > 1e-4);
        frame.bitangent = normalize(cross(normal, frame.tangent));
    } else {
        // Cliff / wall face: project across the horizontal axis and down world Y.
        let b_raw = vec3<f32>(0.0, 1.0, 0.0) - normal * normal.y;
        let b_len = length(b_raw);
        frame.bitangent = select(vec3<f32>(0.0, 1.0, 0.0), b_raw / b_len, b_len > 1e-4);
        frame.tangent = normalize(cross(frame.bitangent, normal));
        let v = -world_pos.y / tile_size;
        if abs_n.x >= abs_n.z {
            let sign_u = select(1.0, -1.0, normal.x >= 0.0);
            let u = sign_u * (world_pos.z + origin_phase.y) / tile_size;
            frame.uv = vec2<f32>(u, v);
            frame.ddx = vec2<f32>(sign_u * across.z, -across.y) / tile_size;
            frame.ddy = vec2<f32>(sign_u * down.z, -down.y) / tile_size;
        } else {
            let sign_u = select(-1.0, 1.0, normal.z >= 0.0);
            let u = sign_u * (world_pos.x + origin_phase.x) / tile_size;
            frame.uv = vec2<f32>(u, v);
            frame.ddx = vec2<f32>(sign_u * across.x, -across.y) / tile_size;
            frame.ddy = vec2<f32>(sign_u * down.x, -down.y) / tile_size;
        }
    }
    return frame;
}

// How much of the sun or moon comes through the clouds to the world texel at
// `position`.
fn cloud_light(position: vec3<f32>) -> f32 {
    if surface.cloud_edges.w < 0.5 {
        return 1.0;
    }
    let at = vec2<i32>(floor(position.xz * surface.texels_per_metre)) + surface.cloud_at.xy;
    var through = array<f32, 4>(1.0, 0.65, 0.35, 0.35);
    return through[cloud_level(at, bitcast<u32>(surface.cloud_at.z), surface.cloud_edges.xyz)];
}

// --- The painted woods: trees too far off to draw, as `view3d::woods` says how
// thickly they stand. ---

// Two smooth world-anchored noises, 0 to 1, with a corner each 2^`shift` world
// texels.
fn woods_octave(at: vec2<i32>, shift: u32) -> vec2<f32> {
    let cell = at >> vec2<u32>(shift);
    let part = vec2<f32>(at - (cell << vec2<u32>(shift))) / f32(1u << shift);
    let t = part * part * (vec2<f32>(3.0) - 2.0 * part);
    let a = mix(woods_corner(cell, shift), woods_corner(cell + vec2<i32>(1, 0), shift), t.x);
    let b = mix(
        woods_corner(cell + vec2<i32>(0, 1), shift),
        woods_corner(cell + vec2<i32>(1, 1), shift),
        t.x,
    );
    return mix(a, b, t.y);
}

fn woods_corner(cell: vec2<i32>, shift: u32) -> vec2<f32> {
    let h = hash_u32(
        (bitcast<u32>(cell.x) * 0x9e3779b1u) ^ (bitcast<u32>(cell.y) * 0xc2b2ae3du)
            ^ (WOODS_SEED + shift),
    );
    return vec2<f32>(f32(h & 0xffffu), f32(h >> 16u)) / 65535.0;
}

// The same with corners 2^`size` texels apart for any `size`, from the two
// sizes either side of it, so that nothing jumps as the view comes nearer.
fn woods_noise(at: vec2<i32>, size: f32) -> vec2<f32> {
    let finer = u32(size);
    return mix(woods_octave(at, finer), woods_octave(at, finer + 1u), fract(size));
}

// How much of a spot is covered where `share` of the ground round it is, given
// its `noise`: either nearly all of it or nearly none.
fn woods_covered(share: f32, noise: f32) -> f32 {
    // Smooth noise keeps to the middle of its range: spread it out evenly.
    let even = smoothstep(0.12, 0.88, noise);
    return clamp((share - even) * WOODS_EDGE + share, 0.0, 1.0);
}

// The share of the ground hidden, looking along `toward`, by trees that cover
// `cover.x` seen level and `cover.y` seen from above, on ground facing
// `normal`.
fn woods_share(cover: vec2<f32>, toward: vec3<f32>, normal: vec3<f32>) -> f32 {
    let level = sqrt(max(1.0 - toward.y * toward.y, 0.0));
    let trees = (cover.x * level + cover.y * abs(toward.y)) * normal.y;
    return 1.0 - exp(-trees / max(dot(normal, toward), 0.06));
}

struct Woods {
    // How much of the spot is leaves, and their colour.
    leaves: f32,
    rgb: vec3<f32>,
    // How much of the sun or moon the trees leave the spot.
    light: f32,
}

// The woods at `position`, for trees covering `cover`, in the swatch at `leaf`
// in the ramp texture (1 is the first; 0 is no trees).
fn woods_at(position: vec3<f32>, normal: vec3<f32>, cover: vec2<f32>, leaf: u32) -> Woods {
    var out = Woods(0.0, vec3<f32>(0.0), 1.0);
    let to_eye = surface.eye.xyz - position;
    let dist = length(to_eye);
    let shown = smoothstep(surface.woods.x, surface.woods.y, dist);
    if leaf == 0u || cover.y <= 0.0 || shown <= 0.0 {
        return out;
    }
    let toward = to_eye / dist;
    let far = log2(max(dist / max(surface.woods.y, 1000.0), 1.0)) / log2(WOODS_GAIN_BY);
    let thick = cover * mix(WOODS_GAIN.x, WOODS_GAIN.y, min(far, 1.0));

    // How much of the ground's length is seen, and how many of its texels a
    // canvas pixel covers across the view.
    let seen = clamp(dot(normal, toward), 0.0, 1.0);
    let pixel = dist * surface.woods.z * surface.texels_per_metre;
    let corner = pixel * WOODS_PIXELS / max(seen, 1.0 / WOODS_STRETCH);
    let size = clamp(log2(max(corner, 1.0)), WOODS_FINEST, WOODS_COARSEST);
    let crisp = smoothstep(WOODS_BLUR.x, WOODS_BLUR.y, exp2(size) * seen / pixel);
    let at = vec2<i32>(floor(position.xz * surface.texels_per_metre)) + surface.origin_texels;
    let noise = woods_noise(at, size);
    let share = woods_share(thick, toward, normal);
    out.leaves = mix(share, woods_covered(share, noise.x), crisp) * shown;

    let place = leaf - 1u;
    let swatch = textureLoad(ramp_texture, vec2<u32>(place % RAMP_STEPS, place / RAMP_STEPS), 0);
    // No two trees are quite the same green.
    out.rgb = swatch.rgb * mix(0.55, 1.1, mix(0.25, noise.y, crisp));

    // A tree's shadow lies away from the sun: a spot is in the shadow of the
    // trees that stand from it toward the sun.
    let sun = surface.sun_dir.xyz;
    if sun.y > 0.0 {
        let step = normalize(sun.xz + vec2<f32>(1e-4, 0.0)) * exp2(size) * 0.7;
        let shadow = woods_noise(at + vec2<i32>(step), size);
        let shaded = woods_share(thick, sun, normal);
        let dark = mix(shaded, woods_covered(shaded, shadow.x), crisp);
        // Leaves shade each other, but the sunny side of a crown is seen too.
        out.light = 1.0 - dark * mix(0.85, 0.35, out.leaves) * shown;
    }
    return out;
}

// --- End of the painted woods. ---

// What metal mirrors along `way`, less the flat ambient light: the sky or the
// ground, blurred together at the horizon by how rough the metal is.
fn mirrored_light(way: vec3<f32>, roughness: f32) -> vec3<f32> {
    let low = 1.0 - clamp(way.y / MIRROR_TOP, 0.0, 1.0);
    let sky = mix(surface.mirrored[0].rgb, surface.mirrored[1].rgb, low * low * low);
    return mix(surface.mirrored[2].rgb, sky, smoothstep(-roughness, roughness, way.y));
}

// The flat palette swatch colour of the surface at `in` (fallback path).
fn pixel_base(in: VertexOutput, surf_flags: u32) -> vec3<f32> {
@if(VERTEX_COLORS)
    let ramp = i32(u32(round(in.color.x)) & ((1u << UNDER_SHIFT) - 1u));
@else
    let ramp = 0;

@if(VERTEX_COLORS)
    let base_step = i32(share_of(in.color.y).y);
@else
    let base_step = 0;

    var noise = 0;
    if (surf_flags & FLAG_GROUND_NOISE) != 0u {
        let tx = i32(floor(in.world_position.x * surface.texels_per_metre)) + surface.origin_texels.x;
        let ty = i32(floor(in.world_position.y * surface.texels_per_metre));
        let tz = i32(floor(in.world_position.z * surface.texels_per_metre)) + surface.origin_texels.y;
        noise = texel_noise_shift(tx, ty, tz);
    }

    var extra = 0;
    if (surf_flags & FLAG_SHADE_STEP) != 0u {
        extra = -1;
    }

    let ramp_dims = textureDimensions(ramp_texture);
    let clamped_ramp = clamp(ramp, 0, i32(ramp_dims.y) - 1);
    let ramp_meta = textureLoad(ramp_texture, vec2<i32>(0, clamped_ramp), 0);
    let step_count = max(i32(round(ramp_meta.a * 255.0)), 1);
    let step = clamp(base_step + noise + extra, 0, step_count - 1);
    let swatch = textureLoad(ramp_texture, vec2<i32>(step, clamped_ramp), 0);
    return swatch.rgb;
}

// The colour at `place` in the ramp texture, counted from 1.
fn swatch_at(place: u32) -> vec3<f32> {
    let at = place - 1u;
    return textureLoad(ramp_texture, vec2<u32>(at % RAMP_STEPS, at / RAMP_STEPS), 0).rgb;
}

// The world texel at `position`, across and down.
fn texel_at(position: vec3<f32>) -> vec2<i32> {
    return vec2<i32>(floor(position.xz * surface.texels_per_metre)) + surface.origin_texels;
}

// The base colour of water `depth` metres deep, from its `shallow` colour, on
// ramp `ramp`, to its `deep` one. Seen along its face it shows the sky, which is
// the shallow's pale colour, and it glints at the top of the ramp on world
// texels, most on the sun's glitter path.
fn water_base(
    in: VertexOutput,
    shallow: vec3<f32>,
    ramp: u32,
    deep: vec3<f32>,
    depth: f32,
    blur: f32,
) -> vec3<f32> {
    let n = normalize(in.world_normal);
    let to_eye = surface.eye.xyz - in.world_position.xyz;
    let dist = length(to_eye);
    let v = to_eye / max(dist, 1e-4);
    let at = texel_at(in.world_position.xyz);
    if surface.glint.x > 0u && dist < GLINT_REACH {
        var chance = surface.glint.x;
        if dot(reflect(-v, n), surface.sun_dir.xyz) > GLITTER_COS {
            chance = min(chance * GLITTER_BOOST, 256u);
        }
        // Fewer and fewer toward the end of their reach.
        let fade = min((GLINT_REACH - dist) / (GLINT_REACH * 0.5), 1.0);
        if water_glint(at.x, at.y, surface.glint.y, u32(f32(chance) * fade)) {
            let steps = max(i32(round(textureLoad(ramp_texture, vec2<u32>(0u, ramp), 0).a * 255.0)), 1);
            return textureLoad(ramp_texture, vec2<i32>(steps - 1, i32(ramp)), 0).rgb;
        }
    }
    var deepness = clamp(depth / surface.water.y, 0.0, 1.0);
    if surface.water.z > 0.5 {
        deepness = ceil(deepness * 3.0) / 3.0;
    }
    let sky = smoothstep(0.0, 1.0, (GRAZING_SIN.x - dot(v, n)) / (GRAZING_SIN.x - GRAZING_SIN.y));
    deepness *= 1.0 - sky * GRAZING_MOST;
    return mix(shallow, deep, dithered(deepness, at, blur));
}

// How much of a cliff is its accent at `position`, in level beds of two
// thicknesses. A canvas pixel covers `tall` metres of height there.
fn strata_share(position: vec3<f32>, tall: f32) -> f32 {
    let wave = macro_variation(position) * BED_WAVE;
    let up = vec2<f32>(position.y + wave) / BEDS;
    let bed = vec2<i32>(floor(up));
    let thin = f32(hash_u32(bitcast<u32>(bed.x) * 0x9e3779b1u) & 0xffffu) / 65535.0;
    let thick = f32(hash_u32(bitcast<u32>(bed.y) * 0xc2b2ae3du ^ 0x5eedu) & 0xffffu) / 65535.0;
    let shown = select(vec2<f32>(0.0), vec2<f32>(1.0), vec2<f32>(thin, thick) < BED_SHARE);
    let even = smoothstep(vec2<f32>(0.25), vec2<f32>(0.8), vec2<f32>(tall) / BEDS);
    let share = mix(shown, BED_SHARE, even);
    return 1.0 - (1.0 - share.x) * (1.0 - share.y);
}

// What one ground looks like: its colour, the way its texture's grain faces in
// its tangent frame, how rough it is, and the frame.
struct Look {
    rgb: vec3<f32>,
    grain: vec3<f32>,
    roughness: f32,
    frame: SurfaceFrame,
}

// The look of texture `layer_u` at `in`, on ground whose palette colour is
// `swatch`.
fn textured(
    in: VertexOutput,
    layer_u: u32,
    swatch: vec3<f32>,
    tint: bool,
    geom_n: vec3<f32>,
    across: vec3<f32>,
    down: vec3<f32>,
) -> Look {
    let layer = i32(layer_u);
    let tile_size = max(tile_size_for(layer_u), 0.1);
    let frame = surface_frame(in.world_position.xyz, across, down, geom_n, tile_size);

    let uv = frame.uv;
    let ddx = frame.ddx * TEXTURE_SOFTNESS;
    let ddy = frame.ddy * TEXTURE_SOFTNESS;
    let side = f32(textureDimensions(albedo_textures).x);
    let texel_uv = sharp_texels(uv, ddx, ddy, side);
    var rgb = textureSampleGrad(albedo_textures, albedo_sampler, texel_uv, layer, ddx, ddy).rgb;
    if tint {
        // The last mipmap is the whole texture's mean.
        let last = textureNumLevels(albedo_textures) - 1u;
        let mean = textureLoad(albedo_textures, vec2<u32>(0u), layer, last).rgb;
        let grey = vec3<f32>(0.2126, 0.7152, 0.0722);
        rgb = clamp(swatch * (dot(rgb, grey) / max(dot(mean, grey), 0.01)), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let n_tex = textureSampleGrad(normal_textures, normal_sampler, uv, layer, ddx, ddy).xyz;
    var sampled_normal_ts = n_tex * 2.0 - vec3<f32>(1.0);
    let rough = textureSampleGrad(roughness_textures, roughness_sampler, uv, layer, ddx, ddy).r;

    // Mid-distance: fold the texture into the flat swatch and flatten the
    // normal.
    let calm = distance_calm(in.world_position.xyz);
    if calm > 0.0 {
        rgb = mix(rgb, swatch, calm);
        sampled_normal_ts = normalize(mix(sampled_normal_ts, vec3<f32>(0.0, 0.0, 1.0), calm));
    }
    return Look(rgb, sampled_normal_ts, rough, frame);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    // Taken before any branch, where neighbouring pixels still run together.
    let across = dpdx(in.world_position.xyz);
    let down = dpdy(in.world_position.xyz);
@if(VERTEX_COLORS)
    let raw_w = u32(round(in.color.w));
@else
    let raw_w = 0u;
    let surf_flags = raw_w & 0xffu;
    let tex_layer_plus_1 = (raw_w >> 8u) & 0xffu;
    let made_of = min(raw_w >> 16u, MATERIAL_COUNT);
    let own_look = (surf_flags & FLAG_OWN_LOOK) != 0u;

@if(VERTEX_COLORS)
    let raw_x = u32(round(in.color.x));
@else
    let raw_x = 0u;
@if(VERTEX_COLORS)
    var share = share_of(in.color.y).x;
@else
    var share = 0.0;
@if(VERTEX_COLORS)
    let surface_id = u32(round(in.color.z));
@else
    let surface_id = 0u;
    let under_place = (raw_x >> UNDER_SHIFT) & 0xffu;
    let under_layer_plus_1 = raw_x >> UNDER_LAYER_SHIFT;

    let active_layers = u32(round(surface.tex_params.z));
    var has_texture = tex_layer_plus_1 > 0u && (tex_layer_plus_1 - 1u) < active_layers;

    // How many world texels a canvas pixel covers, and metres of height.
    let covered = max(length(across), length(down)) * surface.texels_per_metre;
    let blur = dither_blur(covered);
    let tall = max(abs(across.y), abs(down.y));

    let is_water = surface_id == WATER_ID;
    var look = Look();
    look.grain = vec3<f32>(0.0, 0.0, 1.0);
    if is_water {
        let shallow = pixel_base(in, surf_flags);
        if under_place > 0u {
            let depth = DEPTH_FROM + share * DEPTH_SPAN;
            if (surf_flags & FLAG_SOLID) == 0u && !water_hides(surface.water, depth, texel_at(in.world_position.xyz), blur) {
                discard;
            }
            let ramp = raw_x & ((1u << UNDER_SHIFT) - 1u);
            look.rgb = water_base(in, shallow, ramp, swatch_at(under_place), depth, blur);
        } else {
            look.rgb = shallow;
        }
    } else {
        // How much of the second ground shows here.
        var second = 0.0;
        if under_place > 0u {
            if (surf_flags & FLAG_STRATA) != 0u {
                second = strata_share(in.world_position.xyz, tall);
            } else {
                // On a steep face a texel's height counts too, or the pattern
                // would run down it in stripes.
                let up = i32(floor(in.world_position.y * surface.texels_per_metre));
                let at = texel_at(in.world_position.xyz) + vec2<i32>(up, up);
                second = dithered(share, at, blur);
            }
        }
        let geom_n = normalize(select(-in.world_normal, in.world_normal, is_front));
        if second < 1.0 {
            if has_texture {
                let swatch = pixel_base(in, surf_flags & ~FLAG_GROUND_NOISE);
                let tint = (surf_flags & FLAG_TINT) != 0u;
                look = textured(in, tex_layer_plus_1 - 1u, swatch, tint, geom_n, across, down);
            } else {
                look.rgb = pixel_base(in, surf_flags);
            }
        }
        if second > 0.0 {
            var other = Look();
            other.grain = vec3<f32>(0.0, 0.0, 1.0);
            other.rgb = swatch_at(under_place);
            let layer = under_layer_plus_1 - 1u;
            if under_layer_plus_1 > 0u && layer < active_layers {
                let tint = (surf_flags & FLAG_TINT_UNDER) != 0u;
                other = textured(in, layer, other.rgb, tint, geom_n, across, down);
                if second >= 1.0 || !has_texture {
                    look.frame = other.frame;
                    look.roughness = other.roughness;
                }
                has_texture = true;
            }
            look.rgb = mix(look.rgb, other.rgb, second);
            look.grain = normalize(mix(look.grain, other.grain, second));
            look.roughness = mix(look.roughness, other.roughness, second);
        }
    }
    var base_rgb = look.rgb;
    let sampled_normal_ts = look.grain;
    let sampled_roughness = look.roughness;
    let frame = look.frame;

    // Bevy tints the base colour by the vertex colour, which here holds the
    // palette numbers, so it is made white.
    var untinted = in;
@if(VERTEX_COLORS)
    untinted.color = vec4<f32>(1.0);
    var pbr_input = pbr_input_from_standard_material(untinted, is_front);
    if own_look {
        base_rgb = pbr_input.material.base_color.rgb;
    }

@if(VERTEX_UVS_A)
    let cover = in.uv;
@else
    let cover = vec2<f32>(0.0);
@if(VERTEX_UVS_B)
    let leaf = select(u32(round(in.uv_b.y)), 0u, own_look);
@else
    let leaf = 0u;
    let woods = woods_at(in.world_position.xyz, normalize(in.world_normal), cover, leaf);
    base_rgb = mix(base_rgb, woods.rgb, woods.leaves);

    var out: FragmentOutput;
    if (surface.flags & VIEW_ALBEDO) != 0u {
        out.color = vec4<f32>(base_rgb, 1.0);
        return out;
    }

    // What it is made of decides its finish, or else the kind of surface.
    var row = finish_row(surface_id);
    if made_of > 0u {
        row = MATERIAL_ROW + made_of - 1u;
    }
    let finish = surface.finishes[row];

    if own_look {
        pbr_input.material.perceptual_roughness =
            max(pbr_input.material.perceptual_roughness, surface.tex_params.y);
    } else if has_texture {
        let macro_mul = 1.0 + macro_variation(in.world_position.xyz) * surface.tex_params.x;
        let shaded_rgb = clamp(base_rgb * macro_mul, vec3<f32>(0.0), vec3<f32>(1.0));
        pbr_input.material.base_color = vec4<f32>(shaded_rgb, 1.0);
        let geom_n = normalize(select(-in.world_normal, in.world_normal, is_front));
        let world_n = normalize(
            frame.tangent * sampled_normal_ts.x
                + frame.bitangent * sampled_normal_ts.y
                + geom_n * sampled_normal_ts.z,
        );
        pbr_input.N = world_n;
        pbr_input.material.perceptual_roughness = max(sampled_roughness, surface.tex_params.y);
    } else {
        pbr_input.material.base_color = vec4<f32>(base_rgb, 1.0);
        pbr_input.material.perceptual_roughness = finish.x;
    }

    if !own_look {
        pbr_input.material.metallic = finish.y;
        pbr_input.material.reflectance = vec3<f32>(finish.z);
    }
    pbr_input.directional_shadow_factor = cloud_light(in.world_position.xyz) * woods.light;
@if(VERTEX_UVS_B)
    pbr_input.directional_shadow_factor *=
        select(smoothstep(-FAR_SHADOW_EDGE, FAR_SHADOW_EDGE, in.uv_b.x), 1.0, own_look);
    out.color = apply_pbr_lighting(pbr_input);
    // Bevy lights metal with one flat ambient colour. Mirror the sky and the
    // ground in its place.
    let metal = pbr_input.material.metallic;
    if metal > 0.0 {
        let rough = pbr_input.material.perceptual_roughness;
        let facing = max(dot(pbr_input.N, pbr_input.V), 0.0001);
        let share = EnvBRDFApprox(pbr_input.material.base_color.rgb, F_AB(rough, facing));
        let light = mirrored_light(reflect(-pbr_input.V, pbr_input.N), rough);
        let lit = out.color.rgb + metal * share * light;
        out.color = vec4<f32>(max(lit, vec3<f32>(0.0)), out.color.a);
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
