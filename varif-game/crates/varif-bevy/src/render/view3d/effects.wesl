// Effects and composite (Pixel Vista roadmap step 48, spec §1.2 steps 3 and
// 4, §3.1, §4.2, D12, D13 and D19).
//
// Two entry points share this module:
// - `effects_fragment` draws the EFFECTS target (Rgba16Float, premultiplied,
//   HDR): low fog, up to four fires and up to three chimney smokes
//   (step 61), each a world-space volume marched
//   along the pixel's ray and cut off at the surface depth, so they are
//   depth-tested against the ground.
// - `composite_fragment` runs after the outline pass: the sky
//   dome where ID == 0 (the lighting key's two sky colours in bands, 2x2
//   ordered dither anchored to the dome, sun, moon and stars), distance haze in 4 undithered bands on surfaces, the
//   EFFECTS target over that. The result stays HDR: Bevy's bloom and tone
//   curve run after it.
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
    // xyz: the fog bank's low corner; w: its density per metre at the floor.
    fog_min: vec4<f32>,
    // xyz: its high corner; w: 1 when there is a fog bank.
    fog_max: vec4<f32>,
    // xyz: a fire's base; w: its radius.
    fires: array<vec4<f32>, 4>,
    fire_heights: vec4<f32>,
    haze_bands: vec4<f32>,
    haze_amounts: vec4<f32>,
    dome_cell: f32,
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
    // The cloud deck (step H1). xy: added to a texel from the view's origin,
    // the deck's texel over it; z: its seed's bits.
    cloud_at: vec4<i32>,
    // xyz: where its three tones begin; w: 1 when there is a deck.
    cloud_edges: vec4<f32>,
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

const SKY_TOP: f32 = 1.0471976; // 60 degrees: the zenith colour is reached here.
const SKY_LEVELS: f32 = 16.0;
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
const CLOUD_HEIGHT: f32 = 1500.0;
const CLOUD_CURVE: f32 = 0.1;
const CLOUD_FADE_FROM: f32 = 0.01;
const CLOUD_FADE_TO: f32 = 0.08;
const CLOUD_THIN: f32 = 0.6;
const TEXELS_PER_METRE: f32 = 4.0;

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

// The low fog over `ray`: premultiplied colour and coverage, and where it
// starts along the ray.
fn fog_over(ray: Ray) -> vec4<f32> {
    if fx.fog_max.w < 0.5 {
        return vec4<f32>(0.0);
    }
    let lo = fx.fog_min.xyz;
    let hi = fx.fog_max.xyz;
    let span = box_span(ray, lo, hi);
    if span.y <= span.x {
        return vec4<f32>(0.0);
    }
    let dt = (span.y - span.x) / f32(MARCH_STEPS);
    var depth = 0.0;
    for (var i = 0u; i < MARCH_STEPS; i = i + 1u) {
        let p = ray.origin + ray.dir * (span.x + (f32(i) + 0.5) * dt);
        let up = clamp((p.y - lo.y) / max(hi.y - lo.y, 1e-3), 0.0, 1.0);
        depth = depth + fx.fog_min.w * (1.0 - up) * dt;
    }
    // Not posterised: the camera is inside it, and steps would ring it round.
    let alpha = 1.0 - exp(-depth);
    let colour = mix(fx.fog_colour.rgb, sun_colour(), FOG_SUN_TINT * fx.fog_colour.w);
    return vec4<f32>(colour * alpha, alpha);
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

@fragment
fn effects_fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    let p = clamp(vec2<i32>(in.position.xy), vec2<i32>(0), dims - vec2<i32>(1));
    let ray = pixel_ray(p, dims, textureLoad(depth_tex, p, 0));
    var out = fog_over(ray);
    let fog_start = box_span(ray, fx.fog_min.xyz, fx.fog_max.xyz).x;
    for (var k = 0u; k < fx.fire_count; k = k + 1u) {
        let fire = fire_over(ray, k);
        if fire.a <= 0.0 {
            continue;
        }
        let to_fire = dot(fx.fires[k].xyz - ray.origin, ray.dir);
        if to_fire < fog_start {
            out = over(fire, out);
        } else {
            out = over(out, fire);
        }
    }
    for (var k = 0u; k < min(fx.smoke_count, 3u); k = k + 1u) {
        let smoke = smoke_over(ray, k);
        if smoke.a <= 0.0 {
            continue;
        }
        let to_smoke = dot(fx.smokes[k].xyz - ray.origin, ray.dir);
        if to_smoke < fog_start {
            out = over(smoke, out);
        } else {
            out = over(out, smoke);
        }
    }
    return out;
}

// --- Composite ---------------------------------------------------------------

// The sky dome along `dir`: from the horizon's colour to the zenith's at
// SKY_TOP in SKY_LEVELS bands, turning fastest near the horizon, 2x2 ordered
// dither on dome cells, then the moon and the sun.
fn sky(dir: vec3<f32>) -> vec3<f32> {
    let elevation = asin(clamp(dir.y, -1.0, 1.0));
    let azimuth = atan2(dir.x, -dir.z);
    let low = 1.0 - clamp(elevation / SKY_TOP, 0.0, 1.0);
    let x = low * low * low * SKY_LEVELS;
    let cell = vec2<i32>(floor(vec2<f32>(azimuth, elevation) / fx.dome_cell));
    var bayer = array<f32, 4>(0.125, 0.625, 0.875, 0.375);
    let threshold = bayer[u32(cell.x & 1) + 2u * u32(cell.y & 1)];
    let level = floor(x) + select(0.0, 1.0, fract(x) > threshold);
    var colour = mix(fx.sky_zenith.rgb, fx.sky_horizon.rgb, min(level, SKY_LEVELS) / SKY_LEVELS);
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

// --- Clouds (step H1): the same in effects.wesl and surface.wesl, and
// mirrored in clouds.rs. ---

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

// How far across a ray in direction `dir` goes before it meets the deck.
fn cloud_reach(dir: vec3<f32>) -> vec2<f32> {
    return dir.xz * (CLOUD_HEIGHT / (max(dir.y, 0.0) + CLOUD_CURVE));
}

// The sky `base` with the cloud deck in front of it along `ray`, sinking
// into it toward the horizon.
fn clouds_over(base: vec3<f32>, ray: Ray) -> vec3<f32> {
    let shows = clamp((ray.dir.y - CLOUD_FADE_FROM) / (CLOUD_FADE_TO - CLOUD_FADE_FROM), 0.0, 1.0);
    if fx.cloud_edges.w < 0.5 || shows <= 0.0 {
        return base;
    }
    let across = ray.origin.xz + cloud_reach(ray.dir);
    let at = vec2<i32>(floor(across * TEXELS_PER_METRE)) + fx.cloud_at.xy;
    let level = cloud_level(at, bitcast<u32>(fx.cloud_at.z), fx.cloud_edges.xyz);
    if level == 0u {
        return base;
    }
    let cover = select(1.0, CLOUD_THIN, level == 1u);
    return mix(base, fx.cloud_tones[level - 1u].rgb, cover * shows);
}

// Haze over a surface `distance` metres along `dir`: 4 bands, no dither, each
// nearer the colour of the sky at the horizon.
fn haze(surface: vec3<f32>, distance: f32, dir: vec3<f32>) -> vec3<f32> {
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
        let stars = stars_over(sky(ray.dir), p, ray.dir);
        base = clouds_over(moon_rim_over(stars, p, dims, ray.dir), ray);
    } else {
        base = haze(textureLoad(surface_tex, p, 0).rgb, ray.surface, ray.dir);
    }
    let fx_here = textureLoad(effects_tex, p, 0);
    return vec4<f32>(base * (1.0 - fx_here.a) + fx_here.rgb, 1.0);
}
