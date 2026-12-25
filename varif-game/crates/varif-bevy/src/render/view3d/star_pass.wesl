// The night's stars (night sky plan, step U2): each is drawn once, as whole
// pixels, into the STARS target, which the composite in `effects.wesl` lays
// over the sky. A star is a near-white body in a red halo: a main star of a
// constellation has a body of five pixels, a plus, and every other star one.
// Stars are blended by the brighter of the two, so a halo never dims a body.
// A star chart's lines between them are dotted, one pixel in three, and stop
// short of the stars.
// `star_pass.rs` mirrors this file on the CPU.

struct StarsUniform {
    clip_from_sky: mat4x4<f32>,
    // Linear colours, by a star's tone: three for the field, then the
    // secondary stars' and the primary stars'.
    bodies: array<vec4<f32>, 5>,
    halos: array<vec4<f32>, 5>,
    fringe: vec4<f32>,
    twinkle: vec4<f32>,
    // The chart's lines, and those of the figure looked at.
    line: vec4<f32>,
    aimed_line: vec4<f32>,
    // The target's size, in pixels.
    size: vec2<f32>,
    time_step: u32,
    // The number of the figure looked at. None has the largest number.
    aimed: u32,
    // How much of the chart shows, 0 to 1.
    chart: f32,
}

@group(0) @binding(0)
var<uniform> sky: StarsUniform;

const SECONDARY: u32 = 3u;
const PRIMARY: u32 = 4u;
const TWINKLE_STEPS: u32 = 12u;
const LINE_GAP: i32 = 3;
const LINE_STEP: i32 = 3;
const LINE_AHEAD: f32 = 0.1;

struct StarPixel {
    @builtin(position) position: vec4<f32>,
    // The pixel the star is in.
    @location(0) @interpolate(flat) at: vec2<f32>,
    @location(1) @interpolate(flat) body: vec3<f32>,
    @location(2) @interpolate(flat) tone: u32,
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

// The pixel a point ahead of the camera is in.
fn pixel_of(clip: vec4<f32>) -> vec2<f32> {
    let ndc = clip.xy / clip.w;
    return floor(vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * sky.size);
}

// A corner of the two triangles over the pixels from `low` to `high`.
fn corner_of(corner: u32, low: vec2<f32>, high: vec2<f32>) -> vec4<f32> {
    let far = vec2<f32>(
        select(0.0, 1.0, corner == 1u || corner == 2u || corner == 4u),
        select(0.0, 1.0, corner == 2u || corner == 4u || corner == 5u),
    );
    let place = mix(low, high + 1.0, far) / sky.size * 2.0 - 1.0;
    return vec4<f32>(place.x, -place.y, 0.5, 1.0);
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
    out.at = pixel_of(clip);
    let tone = min(kind & 0xffu, PRIMARY);
    out.tone = tone;
    out.body = mix(sky.bodies[tone].rgb, sky.twinkle.rgb, twinkle(kind >> 8u));
    let reach = select(1.0, 2.0, tone == PRIMARY);
    out.position = corner_of(corner, out.at - reach, out.at + reach);
    return out;
}

@fragment
fn star_fragment(in: StarPixel) -> @location(0) vec4<f32> {
    let off = abs(vec2<i32>(floor(in.position.xy)) - vec2<i32>(in.at));
    // Steps out from the body: the halo is the first, and its fringe, which
    // the field's stars lack, the second.
    let out = off.x + off.y - select(0, 1, in.tone == PRIMARY);
    if out <= 0 {
        return vec4<f32>(in.body, 1.0);
    }
    if out == 1 {
        return vec4<f32>(sky.halos[in.tone].rgb, 1.0);
    }
    if out > 2 || in.tone < SECONDARY {
        discard;
    }
    return vec4<f32>(sky.fringe.rgb, 1.0);
}

struct LinePixel {
    @builtin(position) position: vec4<f32>,
    // The pixels its two stars are in.
    @location(0) @interpolate(flat) start: vec2<f32>,
    @location(1) @interpolate(flat) end: vec2<f32>,
    @location(2) @interpolate(flat) colour: vec3<f32>,
}

// A line of the chart between the stars toward `a` and `b`, of the figure
// numbered `number`. It is not drawn with either end near or behind the
// camera's side, where no part of it shows.
@vertex
fn line_vertex(
    @builtin(vertex_index) corner: u32,
    @location(0) a: vec3<f32>,
    @location(1) number: u32,
    @location(2) b: vec3<f32>,
    @location(3) same_number: u32,
) -> LinePixel {
    var out: LinePixel;
    out.position = vec4<f32>(2.0, 2.0, 0.5, 1.0);
    let clip_a = sky.clip_from_sky * vec4<f32>(a, 0.0);
    let clip_b = sky.clip_from_sky * vec4<f32>(b, 0.0);
    if min(clip_a.w, clip_b.w) < LINE_AHEAD {
        return out;
    }
    out.start = pixel_of(clip_a);
    out.end = pixel_of(clip_b);
    out.colour = select(sky.line.rgb, sky.aimed_line.rgb, number == sky.aimed);
    out.position = corner_of(corner, min(out.start, out.end), max(out.start, out.end));
    return out;
}

@fragment
fn line_fragment(in: LinePixel) -> @location(0) vec4<f32> {
    let start = vec2<i32>(in.start);
    let way = vec2<i32>(in.end) - start;
    let off = vec2<i32>(floor(in.position.xy)) - start;
    // One pixel for each step along the longer way.
    let steep = abs(way.y) > abs(way.x);
    let long = select(way.x, way.y, steep);
    let short = select(way.y, way.x, steep);
    let steps = abs(long);
    let along = abs(select(off.x, off.y, steep));
    let first = LINE_GAP + 1;
    if along < first || along > steps - first || (along - first) % LINE_STEP != 0 {
        discard;
    }
    let aside = sign(short) * ((2 * abs(short) * along + steps) / (2 * steps));
    if select(off.y, off.x, steep) != aside {
        discard;
    }
    return vec4<f32>(in.colour, sky.chart);
}
