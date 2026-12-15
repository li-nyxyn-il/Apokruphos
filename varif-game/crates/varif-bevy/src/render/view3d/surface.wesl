// Surface shader for the 3D Pixel-Vista view (roadmap step 46, spec §1.2, §2.2, §3.1, §3.2).
//
// Each vertex carries its unshaded palette ramp, base step, surface material id
// and surface flags in vertex colour (r = ramp, g = base_step, b = material_id,
// a = flags). Lighting snaps N·L into 3 lit bands plus a shadow band and shifts
// along the ramp in index space; ground noise is anchored to integer world
// texels shifted by the floating origin so a texel keeps one exact palette
// colour regardless of camera movement or origin rebases.

import bevy_pbr::render::forward_io::VertexOutput;

struct SurfaceUniform {
    // xyz = normalised direction toward the sun; w unused.
    sun_dir: vec4<f32>,
    // xyz = N·L cutoffs for bright (+1), base (0), shade (-1), else shadow (-2).
    band_thresholds: vec4<f32>,
    // Floating origin offset in world texels (x east, y south).
    origin_texels: vec2<i32>,
    texels_per_metre: f32,
    flags: u32,
    // Water glints (step 61): x = a texel's chance in 256 a step, y = the
    // 12 fps step; z, w unused.
    glint: vec4<u32>,
    // xyz = the camera's position in the view's floating-origin metres.
    eye: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> surface: SurfaceUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var ramp_texture: texture_2d<f32>;

const FLAG_GROUND_NOISE: u32 = 1u;
const FLAG_SHADE_STEP: u32 = 2u;
// The far terrain's baked horizon shadow (step 57): the shadow band.
const FLAG_FAR_SHADOW: u32 = 4u;

// Water (step 61, spec §4.2): the surface id of water, how close to the
// surface the eye's ray must be to see the sky in it, how far glints reach,
// and the sun's glitter path. PLACEHOLDERs, mirrored in surface.rs.
const WATER_ID: u32 = 8u;
const GRAZING_SIN: f32 = 0.2;
const GLINT_REACH: f32 = 150.0;
const GLITTER_COS: f32 = 0.9;
const GLITTER_BOOST: u32 = 8u;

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

fn band_shift(normal: vec3<f32>, sun_dir: vec3<f32>, thresholds: vec3<f32>) -> i32 {
    let ndotl = dot(normalize(normal), sun_dir);
    if ndotl > thresholds.x {
        return 1;
    }
    if ndotl > thresholds.y {
        return 0;
    }
    if ndotl > thresholds.z {
        return -1;
    }
    return -2;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
@if(VERTEX_COLORS)
    let ramp = i32(round(in.color.x));
@else
    let ramp = 0;

@if(VERTEX_COLORS)
    let base_step = i32(round(in.color.y));
@else
    let base_step = 0;

@if(VERTEX_COLORS)
    let surf_flags = u32(round(in.color.w));
@else
    let surf_flags = 0u;

    var band = band_shift(in.world_normal, surface.sun_dir.xyz, surface.band_thresholds.xyz);
    if (surf_flags & FLAG_FAR_SHADOW) != 0u {
        band = -2;
    }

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

@if(VERTEX_COLORS)
    let material = u32(round(in.color.z));
@else
    let material = 0u;

    // Water: the sky's pale step at a grazing angle, and glints at the top
    // of the ramp on world texels, most on the sun's glitter path.
    var glint = false;
    if material == WATER_ID {
        let n = normalize(in.world_normal);
        let to_eye = surface.eye.xyz - in.world_position.xyz;
        let dist = length(to_eye);
        let v = to_eye / max(dist, 1e-4);
        if dot(v, n) < GRAZING_SIN {
            extra = extra + 1;
        }
        if surface.glint.x > 0u && dist < GLINT_REACH {
            var chance = surface.glint.x;
            if dot(reflect(-v, n), surface.sun_dir.xyz) > GLITTER_COS {
                chance = min(chance * GLITTER_BOOST, 256u);
            }
            let tx = i32(floor(in.world_position.x * surface.texels_per_metre)) + surface.origin_texels.x;
            let tz = i32(floor(in.world_position.z * surface.texels_per_metre)) + surface.origin_texels.y;
            glint = water_glint(tx, tz, surface.glint.y, chance);
        }
    }

    let ramp_dims = textureDimensions(ramp_texture);
    let clamped_ramp = clamp(ramp, 0, i32(ramp_dims.y) - 1);
    let ramp_meta = textureLoad(ramp_texture, vec2<i32>(0, clamped_ramp), 0);
    let step_count = max(i32(round(ramp_meta.a * 255.0)), 1);
    var step = clamp(base_step + band + noise + extra, 0, step_count - 1);
    if glint {
        step = step_count - 1;
    }
    let swatch = textureLoad(ramp_texture, vec2<i32>(step, clamped_ramp), 0);
    return vec4<f32>(swatch.rgb, 1.0);
}
