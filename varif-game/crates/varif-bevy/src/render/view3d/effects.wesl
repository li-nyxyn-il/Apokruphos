// Effects and composite (Pixel Vista roadmap step 48, spec §1.2 steps 3 and
// 4, §3.1, §4.2, D12, D13 and D19).
//
// Two entry points share this module:
// - `effects_fragment` draws the EFFECTS target (Rgba16Float, premultiplied,
//   HDR): up to four fires and up to three chimney smokes (step 61), each a
//   world-space volume marched along the pixel's ray and cut off at the
//   surface depth, so they are depth-tested against the ground.
// - `composite_fragment` runs after the outline pass: the sky
//   dome where ID == 0 (the lighting key's two sky colours in a smooth
//   gradient, sun, moon and stars), distance haze in 4 undithered bands on
//   surfaces, then the fog and the clouds, then the EFFECTS target. The result
//   stays HDR: Bevy's bloom and tone curve run after it.
//
// The fog and the clouds are marched beforehand (`volumes.wesl`), at half the
// canvas's size and without colour. Here they are laid on the canvas's pixels
// and only then shaded, in a few tones: the air is under the pixels, and the
// shading is over them.
//
// The sky's, the air's, the moon's and the stars' colours come from the
// lighting file (Lighting System Spec B7) and may be off the palette (D19 as
// revised). Fire and the region's sun colour are read from the palette's ramp
// table: a ramp row and a 0..1 position, blended between adjacent steps.
// `effects.rs` mirrors this file on the CPU for the headless tests.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct EffectsUniform {
    view_from_clip: mat4x4<f32>,
    world_from_view: mat4x4<f32>,
    sun_dir: vec4<f32>,
    // xyz: a fire's base; w: its radius.
    fires: array<vec4<f32>, 4>,
    fire_heights: vec4<f32>,
    haze_bands: vec4<f32>,
    haze_amounts: vec4<f32>,
    fire_count: u32,
    time_step: u32,
    torch_row: u32,
    // The region's sun colour (step 59): its ramp row and place along it.
    sun_row: u32,
    sun_pos: f32,
    // How much of the stars shows, 0 to 1.
    star_show: f32,
    // Chimney smoke (step 61). xyz: a smoking chimney's top.
    smokes: array<vec4<f32>, 3>,
    // xyz: the smoke's drift across a metre up; w: how high it rises.
    smoke_lean: vec4<f32>,
    // Linear colours. w of `fog_colour`: how much of the sun shows.
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    fog_colour: vec4<f32>,
    // xyz: toward the moon; w: how much of its disc shows.
    moon_dir: vec4<f32>,
    // Its lit colours, from the brightest to the edge of the dark.
    moon_face: array<vec4<f32>, 4>,
    moon_shadow: vec4<f32>,
    // w: the halo's strength at the edge of a full moon.
    moon_halo: vec4<f32>,
    // w: 1 when the moon has a rim.
    moon_rim: vec4<f32>,
    // The clouds' colours: in shadow, between, and lit.
    cloud_tones: array<vec4<f32>, 3>,
    smoke_count: u32,
}

@group(0) @binding(0)
var<uniform> fx: EffectsUniform;
@group(0) @binding(1)
var ramp_tex: texture_2d<f32>;
@group(0) @binding(2)
var depth_tex: texture_depth_2d;
// Composite only.
@group(0) @binding(3)
var id_tex: texture_2d<u32>;
@group(0) @binding(4)
var surface_tex: texture_2d<f32>;
@group(0) @binding(5)
var effects_tex: texture_2d<f32>;
// The night's stars, drawn by `star_pass.wesl`: 1 in alpha where one is.
@group(0) @binding(6)
var stars_tex: texture_2d<f32>;
// The fog and the clouds, from `volumes.wesl`, which says what is in each
// channel.
@group(0) @binding(7)
var veil_tex: texture_2d<f32>;

const SKY_TOP: f32 = 1.0471976; // 60 degrees: the zenith colour is reached here.
const SUN_RADIUS: f32 = 0.0157080; // 0.9 degrees.
const SUN_LIMB: f32 = 0.0026180; // 0.15 degrees.
const SUN_BRIGHTNESS: f32 = 16.0;
const SUN_WHITE: f32 = 0.7;
const SUN_GLOW: f32 = 0.3490659; // 20 degrees.
const SUN_GLOW_STRENGTH: f32 = 2.0;
const SUN_GLOW_FALL: f32 = 0.35;
const HAZE_SUN_TINT: f32 = 0.3;
const FOG_SUN_TINT: f32 = 0.2;
const MOON_RADIUS: f32 = 0.0305433; // 1.75 degrees.
const MOON_GLOW: f32 = 0.0698132; // 4 degrees.
const MOON_GLOW_SOFTNESS: f32 = 0.35;
const MOON_GLOW_CHORDS: u32 = 8u;
const MOON_STEP_1: f32 = 0.55;
const MOON_STEP_2: f32 = 0.3;
const MOON_STEP_3: f32 = 0.1;
const ALPHA_STEPS: f32 = 6.0;
const MARCH_STEPS: u32 = 8u;
const FIRE_GRID: f32 = 10.0;
const FIRE_GLOW: f32 = 2.0;
const FIRE_DENSITY: f32 = 6.0;
const NO_SURFACE: f32 = 1e9;
const SMOKE_RADIUS: f32 = 0.3;
const SMOKE_SPREAD: f32 = 0.12;
const SMOKE_GRID: f32 = 3.0;
const SMOKE_RISE_PER_STEP: f32 = 0.1;
const SMOKE_DENSITY: f32 = 1.5;
const SMOKE_SHADE: f32 = 0.6;
// Tones the fog's and the clouds' light is told in, and how much of the way
// from one to the next is a blend.
const VEIL_TONES: f32 = 5.0;
const VEIL_BLEND: f32 = 0.4;
// How soon a pixel takes nothing from a texel of air that stopped at another
// distance, in doublings of it.
const VEIL_NEAR: f32 = 0.12;
const VEIL_SUN_GLOW: f32 = 0.9;
const HAZE_IS_LOW: f32 = 0.85;
const HAZE_HIGH: f32 = 0.35;
const HAZE_HIGH_UP: f32 = 6000.0;
const HAZE_HIGHEST: f32 = 0.2;
const HAZE_HIGHEST_UP: f32 = 10000.0;
const HAZE_PLANET: f32 = 6371000.0;

fn hash_u32(v_in: u32) -> u32 {
    var v = v_in;
    v = v ^ (v >> 16u);
    v = v * 0x7feb352du;
    v = v ^ (v >> 15u);
    v = v * 0x846ca68bu;
    v = v ^ (v >> 16u);
    return v;
}

fn posterise(a: f32) -> f32 {
    return round(clamp(a, 0.0, 1.0) * ALPHA_STEPS) / ALPHA_STEPS;
}

// The colour at `pos` (0 darkest, 1 lightest) along ramp `row`, blended
// between its two nearest steps.
fn ramp_colour(row: u32, pos: f32) -> vec3<f32> {
    let first = textureLoad(ramp_tex, vec2<i32>(0, i32(row)), 0);
    let steps = max(u32(round(first.a * 255.0)), 1u);
    let x = clamp(pos, 0.0, 1.0) * f32(steps - 1u);
    let i = u32(floor(x));
    let j = min(i + 1u, steps - 1u);
    let a = textureLoad(ramp_tex, vec2<i32>(i32(i), i32(row)), 0).rgb;
    let b = textureLoad(ramp_tex, vec2<i32>(i32(j), i32(row)), 0).rgb;
    return mix(a, b, x - f32(i));
}

fn sun_colour() -> vec3<f32> {
    return ramp_colour(fx.sun_row, fx.sun_pos);
}

fn on_moon(dir: vec3<f32>) -> bool {
    return dot(dir, fx.moon_dir.xyz) > cos(MOON_RADIUS);
}

// The sky `base` with the star drawn at `pixel`, if any, over it. None shows
// over the moon's disc, lit or dark.
fn stars_over(base: vec3<f32>, pixel: vec2<i32>, dir: vec3<f32>) -> vec3<f32> {
    if fx.star_show <= 0.0 || on_moon(dir) {
        return base;
    }
    let star = textureLoad(stars_tex, pixel, 0);
    return mix(base, star.rgb, star.a * fx.star_show);
}

// How much of a full moon's halo is seen at `at`, beside the disc, in its
// radii from its middle: x toward the sun, y along the edge of the dark, which
// crosses the middle at x = `edge` (-1 when full, 1 when new). The disc is cut
// into chords along x; each point of one that is lit glows by the inverse cube
// of how far off it is, summed over the chord exactly. The share is then
// sharpened, to keep the dark side dark.
fn moon_halo_share(at: vec2<f32>, edge: f32) -> f32 {
    var lit = 0.0;
    var whole = 0.0;
    for (var i = 0u; i < MOON_GLOW_CHORDS; i = i + 1u) {
        let y = (2.0 * f32(i) + 1.0) / f32(MOON_GLOW_CHORDS) - 1.0;
        let half_chord = sqrt(1.0 - y * y);
        let off = (at.y - y) * (at.y - y) + MOON_GLOW_SOFTNESS * MOON_GLOW_SOFTNESS;
        let ends = vec3<f32>(-half_chord, edge * half_chord, half_chord) - at.x;
        let sums = ends / (off * sqrt(ends * ends + off));
        lit = lit + sums.z - sums.y;
        whole = whole + sums.z - sums.x;
    }
    return smoothstep(0.0, 1.0, lit / whole);
}

// The sky `base` along `dir` with the moon over it: a ball lit from where the
// sun is, in four steps down to the edge of the dark, and a smooth halo round
// it that comes from the lit part alone. The dark part comes in with the stars
// it hides.
fn moon_over(base: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let moon = fx.moon_dir.xyz;
    let away = acos(clamp(dot(dir, moon), -1.0, 1.0));
    if fx.moon_dir.w <= 0.0 || away >= MOON_GLOW {
        return base;
    }
    let to_sun = clamp(dot(moon, fx.sun_dir.xyz), -1.0, 1.0);
    let across = (dir - moon * dot(dir, moon)) / sin(MOON_RADIUS);
    let sunward = fx.sun_dir.xyz - moon * to_sun;
    if away >= MOON_RADIUS {
        let x = dot(across, sunward) / max(length(sunward), 1e-4);
        let y = sqrt(max(dot(across, across) - x * x, 0.0));
        let fall = 1.0 - (away - MOON_RADIUS) / (MOON_GLOW - MOON_RADIUS);
        let glow = fall * fall * fx.moon_halo.w * moon_halo_share(vec2<f32>(x, y), to_sun);
        return mix(base, fx.moon_halo.rgb, glow * fx.moon_dir.w);
    }
    // The point of the ball seen here: `out` toward the eye, `side` toward
    // the sun across the disc.
    let out = sqrt(max(1.0 - dot(across, across), 0.0));
    let side = dot(across, sunward);
    let light = side - out * to_sun;
    if light <= 0.0 {
        return mix(base, fx.moon_shadow.rgb, fx.star_show);
    }
    let step = select(0u, 1u, light < MOON_STEP_1) + select(0u, 1u, light < MOON_STEP_2)
        + select(0u, 1u, light < MOON_STEP_3);
    return mix(base, fx.moon_face[step].rgb, fx.moon_dir.w);
}

fn linear_distance(ndc_depth: f32) -> f32 {
    if ndc_depth <= 1e-7 {
        return NO_SURFACE;
    }
    let view_pos = fx.view_from_clip * vec4<f32>(0.0, 0.0, ndc_depth, 1.0);
    if abs(view_pos.w) <= 1e-7 {
        return NO_SURFACE;
    }
    return max(-view_pos.z / view_pos.w, 0.0);
}

struct Ray {
    origin: vec3<f32>,
    dir: vec3<f32>,
    // How far along `dir` the surface is, or NO_SURFACE.
    surface: f32,
}

fn pixel_view_dir(pixel: vec2<i32>, dims: vec2<i32>) -> vec3<f32> {
    let uv = (vec2<f32>(pixel) + vec2<f32>(0.5)) / vec2<f32>(dims);
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let near = fx.view_from_clip * vec4<f32>(ndc, 1.0, 1.0);
    return normalize(near.xyz / near.w);
}

// Where `pixel` looks.
fn pixel_dir(pixel: vec2<i32>, dims: vec2<i32>) -> vec3<f32> {
    return normalize((fx.world_from_view * vec4<f32>(pixel_view_dir(pixel, dims), 0.0)).xyz);
}

// The sky `base` at `pixel`, seen along `dir`, with the moon's rim over it:
// the disc's pixels with one beside them off it.
fn moon_rim_over(base: vec3<f32>, pixel: vec2<i32>, dims: vec2<i32>, dir: vec3<f32>) -> vec3<f32> {
    if fx.moon_rim.w < 0.5 || !on_moon(dir) {
        return base;
    }
    let inside = on_moon(pixel_dir(pixel + vec2<i32>(1, 0), dims))
        && on_moon(pixel_dir(pixel + vec2<i32>(-1, 0), dims))
        && on_moon(pixel_dir(pixel + vec2<i32>(0, 1), dims))
        && on_moon(pixel_dir(pixel + vec2<i32>(0, -1), dims));
    if inside {
        return base;
    }
    return mix(base, fx.moon_rim.rgb, fx.moon_dir.w);
}

fn pixel_ray(pixel: vec2<i32>, dims: vec2<i32>, depth: f32) -> Ray {
    let view_dir = pixel_view_dir(pixel, dims);
    let dir = pixel_dir(pixel, dims);
    let origin = fx.world_from_view[3].xyz;
    let z = linear_distance(depth);
    var surface = NO_SURFACE;
    if z < NO_SURFACE {
        surface = z / max(-view_dir.z, 1e-4);
    }
    return Ray(origin, dir, surface);
}

// --- Effects pass ------------------------------------------------------------

// Where `ray` is inside the box from `lo` to `hi`, cut at the surface: x..y,
// empty when y <= x.
fn box_span(ray: Ray, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let inv = 1.0 / select(ray.dir, vec3<f32>(1e-6), abs(ray.dir) < vec3<f32>(1e-6));
    let a = (lo - ray.origin) * inv;
    let b = (hi - ray.origin) * inv;
    let near = min(a, b);
    let far = max(a, b);
    let t0 = max(max(max(near.x, near.y), near.z), 0.0);
    let t1 = min(min(min(far.x, far.y), far.z), ray.surface);
    return vec2<f32>(t0, t1);
}

fn fire_noise(cell: vec3<i32>) -> f32 {
    let h = hash_u32(
        (u32(cell.x) * 73856093u) ^ (u32(cell.y) * 19349663u) ^ (u32(cell.z) * 83492791u)
            ^ (fx.time_step * 2654435761u),
    );
    return f32(h & 1023u) / 1023.0;
}

// Fire `k` over `ray`: premultiplied HDR colour and coverage.
fn fire_over(ray: Ray, k: u32) -> vec4<f32> {
    let base = fx.fires[k].xyz;
    let radius = fx.fires[k].w;
    let height = fx.fire_heights[k];
    let half = vec3<f32>(radius, height * 0.5, radius);
    let centre = base + vec3<f32>(0.0, height * 0.5, 0.0);
    // Ray against the flame's ellipsoid, as a unit sphere.
    let o = (ray.origin - centre) / half;
    let d = ray.dir / half;
    let a = dot(d, d);
    let b = dot(o, d);
    let c = dot(o, o) - 1.0;
    let disc = b * b - a * c;
    if disc <= 0.0 {
        return vec4<f32>(0.0);
    }
    let root = sqrt(disc);
    let t0 = max((-b - root) / a, 0.0);
    let t1 = min((-b + root) / a, ray.surface);
    if t1 <= t0 {
        return vec4<f32>(0.0);
    }
    let dt = (t1 - t0) / f32(MARCH_STEPS);
    var glow = 0.0;
    var hottest = 0.0;
    for (var i = 0u; i < MARCH_STEPS; i = i + 1u) {
        let p = ray.origin + ray.dir * (t0 + (f32(i) + 0.5) * dt);
        let u = (p - centre) / half;
        // Hot at the core and low down, fading up the flame.
        let core = max(1.0 - dot(u, u), 0.0) * (1.0 - 0.5 * (u.y * 0.5 + 0.5));
        let cell = vec3<i32>(floor((p - base) * FIRE_GRID));
        let heat = max(core * 1.6 - fire_noise(cell) * 0.6, 0.0);
        glow = glow + heat * dt;
        hottest = max(hottest, heat);
    }
    let alpha = posterise(1.0 - exp(-glow * FIRE_DENSITY));
    if alpha <= 0.0 {
        return vec4<f32>(0.0);
    }
    let colour = ramp_colour(fx.torch_row, clamp(hottest, 0.0, 1.0));
    let intensity = 1.0 + FIRE_GLOW * clamp(hottest, 0.0, 1.0);
    return vec4<f32>(colour * intensity * alpha, alpha);
}

fn smoke_noise(cell: vec3<i32>, k: u32) -> f32 {
    let h = hash_u32(
        (u32(cell.x) * 73856093u) ^ (u32(cell.y) * 19349663u) ^ (u32(cell.z) * 83492791u)
            ^ (k * 2246822519u),
    );
    return f32(h & 1023u) / 1023.0;
}

// Chimney `k`'s smoke over `ray`: a column widening as it rises, leaning
// downwind, its puffs rising a cell at a time. Premultiplied, never HDR.
fn smoke_over(ray: Ray, k: u32) -> vec4<f32> {
    let base = fx.smokes[k].xyz;
    let lean = fx.smoke_lean.xyz;
    let height = fx.smoke_lean.w;
    let reach = SMOKE_RADIUS + SMOKE_SPREAD * height;
    let top = base + lean * height;
    let lo = vec3<f32>(min(base.x, top.x) - reach, base.y, min(base.z, top.z) - reach);
    let hi = vec3<f32>(max(base.x, top.x) + reach, base.y + height, max(base.z, top.z) + reach);
    let span = box_span(ray, lo, hi);
    if span.y <= span.x {
        return vec4<f32>(0.0);
    }
    let rise = f32(fx.time_step) * SMOKE_RISE_PER_STEP;
    let dt = (span.y - span.x) / f32(MARCH_STEPS);
    var depth = 0.0;
    for (var i = 0u; i < MARCH_STEPS; i = i + 1u) {
        let p = ray.origin + ray.dir * (span.x + (f32(i) + 0.5) * dt);
        let h = clamp(p.y - base.y, 0.0, height);
        let centre = base + lean * h;
        let across = vec2<f32>(p.x - centre.x, p.z - centre.z);
        let r = SMOKE_RADIUS + SMOKE_SPREAD * h;
        let core = max(1.0 - dot(across, across) / (r * r), 0.0) * (1.0 - h / height);
        let cell = vec3<i32>(floor(vec3<f32>(across.x, h - rise, across.y) * SMOKE_GRID));
        depth = depth + max(core * 1.5 - smoke_noise(cell, k) * 0.7, 0.0) * dt;
    }
    let alpha = posterise(1.0 - exp(-depth * SMOKE_DENSITY));
    if alpha <= 0.0 {
        return vec4<f32>(0.0);
    }
    let colour = mix(fx.fog_colour.rgb * SMOKE_SHADE, sun_colour(), FOG_SUN_TINT * fx.fog_colour.w);
    return vec4<f32>(colour * alpha, alpha);
}

// `front` over `back`, premultiplied.
fn over(front: vec4<f32>, back: vec4<f32>) -> vec4<f32> {
    return front + back * (1.0 - front.a);
}

// How much is seen of something `far` along a ray through the air of `veil`.
fn seen_through(veil: vec4<f32>, far: f32) -> f32 {
    if veil.y <= 0.0 {
        return 1.0;
    }
    let middle = veil.z / veil.y * 1000.0;
    return 1.0 - veil.y * clamp(far / (2.0 * middle), 0.0, 1.0);
}

@fragment
fn effects_fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    let p = clamp(vec2<i32>(in.position.xy), vec2<i32>(0), dims - vec2<i32>(1));
    let ray = pixel_ray(p, dims, textureLoad(depth_tex, p, 0));
    var out = vec4<f32>(0.0);
    for (var k = 0u; k < fx.fire_count; k = k + 1u) {
        out = over(out, fire_over(ray, k));
    }
    for (var k = 0u; k < min(fx.smoke_count, 3u); k = k + 1u) {
        out = over(out, smoke_over(ray, k));
    }
    if out.a <= 0.0 {
        return out;
    }
    // Dimmed by the air before them.
    var nearest = NO_SURFACE;
    for (var k = 0u; k < fx.fire_count; k = k + 1u) {
        nearest = min(nearest, max(dot(fx.fires[k].xyz - ray.origin, ray.dir), 0.0));
    }
    for (var k = 0u; k < min(fx.smoke_count, 3u); k = k + 1u) {
        nearest = min(nearest, max(dot(fx.smokes[k].xyz - ray.origin, ray.dir), 0.0));
    }
    return out * seen_through(veil_at(p, dims, ray.surface), nearest);
}

// --- Composite ---------------------------------------------------------------

// The sky dome along `dir`: from the horizon's colour to the zenith's at
// SKY_TOP, turning fastest near the horizon, then the moon and the sun.
// Smooth: a dither's dots don't keep to the pixels as the view turns, and
// shimmer.
fn sky(dir: vec3<f32>) -> vec3<f32> {
    let elevation = asin(clamp(dir.y, -1.0, 1.0));
    let low = 1.0 - clamp(elevation / SKY_TOP, 0.0, 1.0);
    let colour = mix(fx.sky_zenith.rgb, fx.sky_horizon.rgb, low * low * low);
    return sun_over(moon_over(colour, dir), dir);
}

// The sky `base` along `dir` with the sun over it: a disc far brighter than
// white, soft at its edge, and a smooth corona in its colour added to the sky.
fn sun_over(base: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let shows = fx.fog_colour.w;
    let away = acos(clamp(dot(dir, fx.sun_dir.xyz), -1.0, 1.0));
    if shows <= 0.0 || away >= SUN_GLOW {
        return base;
    }
    let colour = sun_colour();
    let tint = colour / max(max(max(colour.r, colour.g), colour.b), 1e-4);
    // Out from the disc's edge, in its radii.
    let out = max(away - SUN_RADIUS, 0.0) / SUN_RADIUS;
    let near = 1.0 / (1.0 + out * SUN_GLOW_FALL);
    let fall = 1.0 - away / SUN_GLOW;
    let lit = base + tint * (near * near * fall * fall * SUN_GLOW_STRENGTH * shows);
    let disc = mix(tint, vec3<f32>(1.0), SUN_WHITE) * SUN_BRIGHTNESS;
    let cover = 1.0 - smoothstep(SUN_RADIUS - SUN_LIMB, SUN_RADIUS + SUN_LIMB, away);
    return mix(lit, disc, cover * shows);
}

// The air at `pixel`, whose surface is `surface` along its ray, from the four
// texels of the VEIL target about it. Each stands for one of the canvas's
// pixels, and those that saw as far as this one count for most, so that a
// tree's edge keeps to its own side of the fog behind it.
fn veil_at(pixel: vec2<i32>, dims: vec2<i32>, surface: f32) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(veil_tex)) - vec2<i32>(1);
    let at = (vec2<f32>(pixel) - vec2<f32>(1.0)) * 0.5;
    let low = vec2<i32>(floor(at));
    let part = at - floor(at);
    let far = log2(clamp(surface, 0.1, 300000.0));
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    var alike = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        let step = vec2<i32>(i & 1, i >> 1u);
        let texel = clamp(low + step, vec2<i32>(0), last);
        let stands_for = min(texel * 2 + vec2<i32>(1), dims - vec2<i32>(1));
        let there = pixel_ray(stands_for, dims, textureLoad(depth_tex, stands_for, 0)).surface;
        let off = (log2(clamp(there, 0.1, 300000.0)) - far) / VEIL_NEAR;
        let near = 1.0 / (1.0 + off * off * off * off);
        let sides = mix(vec2<f32>(1.0) - part, part, vec2<f32>(step));
        let share = sides.x * sides.y;
        let weight = share * near + 1e-5;
        sum = sum + textureLoad(veil_tex, texel, 0) * weight;
        weights = weights + weight;
        alike = max(alike, near);
    }
    let veil = sum / weights;
    if veil.y <= 0.0 {
        return vec4<f32>(0.0);
    }
    // None saw as far: only the air before this surface is over it.
    let middle = veil.z / veil.y * 1000.0;
    return veil * mix(clamp(surface / (2.0 * middle), 0.0, 1.0), 1.0, alike);
}

// `x`, 0 to 1, in a few tones with soft edges: no pixel goes back and forth
// between two of them.
fn in_tones(x: f32) -> f32 {
    let steps = clamp(x, 0.0, 1.0) * (VEIL_TONES - 1.0);
    let half = VEIL_BLEND * 0.5;
    return (floor(steps) + smoothstep(0.5 - half, 0.5 + half, fract(steps))) / (VEIL_TONES - 1.0);
}

// How much of the haze there is before air `distance` off: the bands of the
// ground's, run together.
fn haze_before(distance: f32) -> f32 {
    var amount = 0.0;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let edge = fx.haze_bands[i];
        amount = mix(amount, fx.haze_amounts[i], smoothstep(edge * 0.6, edge * 1.6, distance));
    }
    return amount;
}

// `base`, seen along `dir`, with the fog and the clouds of `veil` over it.
fn veil_over(base: vec3<f32>, veil: vec4<f32>, dir: vec3<f32>) -> vec3<f32> {
    if veil.y <= 0.002 {
        return base;
    }
    let light = in_tones(veil.x / veil.y);
    let cloudy = clamp(veil.w / veil.y, 0.0, 1.0);
    let sun = sun_colour() * fx.fog_colour.w;
    let toward_sun = max(dot(dir, fx.sun_dir.xyz), 0.0);
    // The thin of a cloud or of fog lets the sun through from behind.
    let glow = pow(toward_sun, 12.0) * (1.0 - veil.y * 0.8) * VEIL_SUN_GLOW;
    let dark = mix(fx.cloud_tones[0].rgb, fx.cloud_tones[1].rgb, clamp(light * 2.0, 0.0, 1.0));
    let cloud = mix(dark, fx.cloud_tones[2].rgb, clamp(light * 2.0 - 1.0, 0.0, 1.0));
    let fog = mix(fx.fog_colour.rgb, sun_colour(), FOG_SUN_TINT * fx.fog_colour.w)
        * (0.6 + 0.6 * light);
    var colour = mix(fog, cloud, cloudy) + sun * glow;
    // The haze lies low: a cloud overhead is seen through little of it.
    let hazy = haze_before(veil.z / veil.y * 1000.0) * cloudy
        * (1.0 - HAZE_IS_LOW * smoothstep(0.0, 0.5, dir.y));
    colour = mix(colour, mix(fx.fog_colour.rgb, fx.sky_horizon.rgb, 0.75), hazy);
    return mix(base, colour, clamp(veil.y, 0.0, 1.0));
}

// How far off a surface `away` metres along `dir` is as the haze goes, which
// lies low: the higher it stands over the eye, the less of the way to it is
// through the haze. The ground at the end of a short view stays hidden.
fn haze_distance(away: f32, dir: vec3<f32>) -> f32 {
    if fx.haze_amounts.w >= 1.0 && away >= fx.haze_bands.w {
        return away;
    }
    let level = away * length(dir.xz);
    let over = dir.y * away + level * level / (2.0 * HAZE_PLANET);
    let high = mix(1.0, HAZE_HIGH, smoothstep(0.0, HAZE_HIGH_UP, over));
    return away * mix(high, HAZE_HIGHEST, smoothstep(HAZE_HIGH_UP, HAZE_HIGHEST_UP, over));
}

// Haze over a surface `away` metres along `dir`: 4 bands, no dither, each
// nearer the colour of the sky at the horizon.
fn haze(surface: vec3<f32>, away: f32, dir: vec3<f32>) -> vec3<f32> {
    let distance = haze_distance(away, dir);
    var band = 0u;
    for (var i = 0u; i < 4u; i = i + 1u) {
        if distance >= fx.haze_bands[i] {
            band = i + 1u;
        }
    }
    if band == 0u {
        return surface;
    }
    let amount = fx.haze_amounts[band - 1u];
    let toward_sun = pow(max(dot(dir, fx.sun_dir.xyz), 0.0), 4.0) * HAZE_SUN_TINT * fx.fog_colour.w;
    let air = mix(fx.fog_colour.rgb, fx.sky_horizon.rgb, f32(band) / 4.0);
    let tint = mix(air, sun_colour(), toward_sun);
    return mix(surface, tint, amount);
}

@fragment
fn composite_fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(surface_tex));
    let p = clamp(vec2<i32>(in.position.xy), vec2<i32>(0), dims - vec2<i32>(1));
    let id = textureLoad(id_tex, p, 0).r;
    let ray = pixel_ray(p, dims, textureLoad(depth_tex, p, 0));
    var base: vec3<f32>;
    if id == 0u {
        base = moon_rim_over(stars_over(sky(ray.dir), p, ray.dir), p, dims, ray.dir);
    } else {
        base = haze(textureLoad(surface_tex, p, 0).rgb, ray.surface, ray.dir);
    }
    base = veil_over(base, veil_at(p, dims, ray.surface), ray.dir);
    let fx_here = textureLoad(effects_tex, p, 0);
    return vec4<f32>(base * (1.0 - fx_here.a) + fx_here.rgb, 1.0);
}
