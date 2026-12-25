// The night's stars (night sky plan, step U2): each is drawn once, as whole
// pixels, into the STARS target, which the composite in `effects.wesl` lays
// over the sky. A main star of a constellation is a plus of five pixels, and
// every other star is one. `star_pass.rs` mirrors this file on the CPU.

struct StarsUniform {
    clip_from_sky: mat4x4<f32>,
    // Linear colours, by a star's tone: three for the field, then the
    // secondary stars' and the primary stars'.
    tones: array<vec4<f32>, 5>,
    twinkle: vec4<f32>,
    // The target's size, in pixels.
    size: vec2<f32>,
    time_step: u32,
}

@group(0) @binding(0)
var<uniform> sky: StarsUniform;

const SECONDARY: u32 = 3u;
const PRIMARY: u32 = 4u;
const TWINKLE_STEPS: u32 = 12u;

struct StarPixel {
    @builtin(position) position: vec4<f32>,
    // The pixel the star is in.
    @location(0) @interpolate(flat) at: vec2<f32>,
    @location(1) @interpolate(flat) heart: vec3<f32>,
}

// How far a star of beat `beat` is turned to the twinkle colour, 0 to 1. A
// beat of 0 never is.
fn twinkle(beat: u32) -> f32 {
    if beat == 0u {
        return 0.0;
    }
    let half = f32(TWINKLE_STEPS / 2u);
    let at = f32((sky.time_step + beat - 1u) % TWINKLE_STEPS);
    return 1.0 - abs(at - half) / half;
}

// `kind`: the star's tone in the low eight bits, its beat above them.
@vertex
fn star_vertex(
    @builtin(vertex_index) corner: u32,
    @location(0) dir: vec3<f32>,
    @location(1) kind: u32,
) -> StarPixel {
    var out: StarPixel;
    // Out of sight unless it turns out to show.
    out.position = vec4<f32>(2.0, 2.0, 0.5, 1.0);
    let clip = sky.clip_from_sky * vec4<f32>(dir, 0.0);
    if clip.w <= 1e-4 {
        return out;
    }
    let ndc = clip.xy / clip.w;
    out.at = floor(vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * sky.size);
    let tone = min(kind & 0xffu, PRIMARY);
    out.heart = mix(sky.tones[tone].rgb, sky.twinkle.rgb, twinkle(kind >> 8u));
    // Two triangles over the star's pixels.
    let reach = select(0.0, 1.0, tone == PRIMARY);
    let far = vec2<f32>(
        select(0.0, 1.0, corner == 1u || corner == 2u || corner == 4u),
        select(0.0, 1.0, corner == 2u || corner == 4u || corner == 5u),
    );
    let pixel = out.at - reach + far * (1.0 + 2.0 * reach);
    let place = pixel / sky.size * 2.0 - 1.0;
    out.position = vec4<f32>(place.x, -place.y, 0.5, 1.0);
    return out;
}

@fragment
fn star_fragment(in: StarPixel) -> @location(0) vec4<f32> {
    let off = abs(floor(in.position.xy) - in.at);
    let away = off.x + off.y;
    if away > 1.5 {
        discard;
    }
    // A plus is brightest at its heart.
    let colour = select(in.heart, sky.tones[SECONDARY].rgb, away > 0.5);
    return vec4<f32>(colour, 1.0);
}
