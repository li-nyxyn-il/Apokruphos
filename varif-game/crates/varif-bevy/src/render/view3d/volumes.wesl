// Volumes: the fog, the clouds and the rain under them, marched through as
// real air. Drawn at half the canvas's size, before anything lies over it:
// what is kept is the shape of the air alone, not its colour. The composite
// (`effects.wesl`) lays it on the canvas's pixels and only then shades it, so
// the air is under the pixels and the light is over them.
//
// Each texel of the VEIL target (Rgba16Float), all weighed by how much of the
// view the air covers:
// - r: how much light reaches it, 0 (the heart of a cloud) to 1 (its lit edge).
// - g: how much of the view it covers.
// - b: how far off it is, in kilometres.
// - a: how much of it is cloud, not fog.
//
// The fog's depth and the wind come from `volumes/air.rs`, the clouds' cover
// from `clouds.rs`, whose shadows lie on the ground.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct AirUniform {
    view_from_clip: mat4x4<f32>,
    world_from_view: mat4x4<f32>,
    // Each grid of air, finest first. xy: its low corner, in the view's metres;
    // z: one over how wide it is; w: how many of its seconds pass in one.
    grids: array<vec4<f32>, 3>,
    // What heights in each grid are measured from, in metres above the sea.
    grid_levels: vec4<f32>,
    // xyz: toward the sun or the moon; w: seconds, for the billows.
    light: vec4<f32>,
    // xyz: added to a place in the view's metres, its place in the noise; w:
    // how thick the fog is, by the metre.
    fog: vec4<f32>,
    // xy: added to a place, its place under the clouds' cover, in metres; z:
    // one over how wide the cover is; w: 1 when there are any.
    cover_at: vec4<f32>,
    // The clouds' cover at which their edge begins and at which they are
    // thickest; z: how much there is everywhere; w: how thick, by the metre.
    cover: vec4<f32>,
    // The clouds' foot above the sea and how high they stand, in metres; z:
    // how thickly rain or snow falls under them, by the metre; w: how much
    // cloud the mountains raise.
    deck: vec4<f32>,
    // xy: how far the rain leans as it falls a metre; z: how far it has
    // fallen, in metres; w: the highest cloud on a mountain, or 0.
    rain: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> air: AirUniform;
@group(0) @binding(1)
var depth_tex: texture_depth_2d;
// Layers 0 to 2, a grid each: the ground, the fog's depth, how fast it runs.
// Layers 3 and 4, the two wide grids: the mountains' cloud, its height, the wind.
@group(0) @binding(2)
var maps: texture_2d_array<f32>;
@group(0) @binding(3)
var cover_tex: texture_2d<f32>;
@group(0) @binding(4)
var noise_tex: texture_3d<f32>;
@group(0) @binding(5)
var held: sampler;
@group(0) @binding(6)
var tiled: sampler;

const NO_SURFACE: f32 = 1e9;
const PLANET_DIAMETER: f32 = 12742000.0;
const NOISE_SIDE: f32 = 64.0;
// A block of noise, in metres, for each kind of air. Powers of two, so that
// all of them fit the same shift of the view's origin.
const FOG_BLOCK: f32 = 512.0;
const FAR_FOG_BLOCK: f32 = 4096.0;
const CLOUD_BLOCK: f32 = 8192.0;
const CLOUD_WISPS: f32 = 2048.0;
const RAIN_BLOCK: f32 = 2048.0;
const FOG_STEPS: u32 = 56u;
const FOG_FARTHEST: f32 = 60000.0;
const CLOUD_STEPS: u32 = 110u;
// Short steps of open air after which the long ones come back.
const CLOUD_CLOSE: u32 = 5u;
const CLOUD_FARTHEST: f32 = 160000.0;
const CLOUD_NEAREST: f32 = 250.0;
const RAIN_NEAREST: f32 = 600.0;
// How deep the thickest cloud on a mountain is, up and down from its middle, in
// the grids of 256 m and of 2 km.
const NEAR_SUMMITS: f32 = 320.0;
const FAR_SUMMITS: f32 = 1200.0;
// Seconds of a grid's own time in which the billows are carried along before
// they are let go: two sets of them take turns.
const CARRIED: f32 = 14.0;

struct Ray {
    origin: vec3<f32>,
    dir: vec3<f32>,
    surface: f32,
}

fn pixel_ray(pixel: vec2<i32>, dims: vec2<i32>, depth: f32) -> Ray {
    let uv = (vec2<f32>(pixel) + vec2<f32>(0.5)) / vec2<f32>(dims);
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let near = air.view_from_clip * vec4<f32>(ndc, 1.0, 1.0);
    let view_dir = normalize(near.xyz / near.w);
    let dir = normalize((air.world_from_view * vec4<f32>(view_dir, 0.0)).xyz);
    var surface = NO_SURFACE;
    if depth > 1e-7 {
        let p = air.view_from_clip * vec4<f32>(0.0, 0.0, depth, 1.0);
        if abs(p.w) > 1e-7 {
            surface = max(-p.z / p.w, 0.0) / max(-view_dir.z, 1e-4);
        }
    }
    return Ray(air.world_from_view[3].xyz, dir, surface);
}

// How high the point `t` along `ray` is above the sea: the ground is drawn
// sunk by the planet's curve, and the air sinks with it.
fn height_along(ray: Ray, t: f32) -> f32 {
    let across = t * t * max(1.0 - ray.dir.y * ray.dir.y, 0.0);
    return ray.origin.y + ray.dir.y * t + across / PLANET_DIAMETER;
}

// The noise at `p` in a block `block` metres wide, seen with steps `step` long.
fn noise(p: vec3<f32>, block: f32, step: f32) -> vec2<f32> {
    let size = log2(max(step * NOISE_SIDE / block, 1.0));
    return textureSampleLevel(noise_tex, tiled, p / block, size).rg;
}

// The same, carried along at `run` metres a second.
fn carried_noise(p: vec3<f32>, run: vec2<f32>, rate: f32, block: f32, step: f32) -> vec2<f32> {
    let turn = air.light.w / CARRIED;
    let a = fract(turn);
    let b = fract(turn + 0.5);
    let along = vec3<f32>(run.x, 0.0, run.y) * (CARRIED * rate);
    let first = noise(p - along * (a - 0.5), block, step);
    let second = noise(p - along * (b - 0.5) + vec3<f32>(block * 0.37), block, step);
    return mix(first, second, abs(1.0 - 2.0 * a));
}

// How far inside grid `k` the place `xz` is: 0 at its edge, 1 well within it.
fn within(xz: vec2<f32>, k: u32) -> f32 {
    let uv = (xz - air.grids[k].xy) * air.grids[k].z;
    let edge = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
    return clamp(edge * 10.0, 0.0, 1.0);
}

fn map_at(xz: vec2<f32>, k: u32, layer: u32) -> vec4<f32> {
    let uv = (xz - air.grids[k].xy) * air.grids[k].z;
    return textureSampleLevel(maps, held, uv, layer, 0.0);
}

struct Lie {
    // The ground's height above the sea, the fog's depth, and how fast it runs.
    ground: f32,
    deep: f32,
    run: vec2<f32>,
    rate: f32,
}

fn lie_in(xz: vec2<f32>, k: u32) -> Lie {
    let m = map_at(xz, k, k);
    return Lie(m.x + air.grid_levels[k], m.y, m.zw, air.grids[k].w);
}

// The fog's lie at `xz`, from the finest grid that has it.
fn fog_lie(xz: vec2<f32>) -> Lie {
    var k = 0u;
    var part = within(xz, 0u);
    if part <= 0.0 {
        k = 1u;
        part = within(xz, 1u);
        if part <= 0.0 {
            k = 2u;
            part = 1.0;
        }
    }
    var lie = lie_in(xz, k);
    if part < 1.0 && k < 2u {
        let next = lie_in(xz, k + 1u);
        lie.ground = mix(next.ground, lie.ground, part);
        lie.deep = mix(next.deep, lie.deep, part);
    }
    if k == 2u {
        lie.deep = lie.deep * within(xz, 2u);
    }
    return lie;
}

// Air met along a ray, and what the light does in it.
struct Seen {
    light: f32,
    distance: f32,
    cloud: f32,
    // How much is seen through it.
    through: f32,
}

fn meet(seen: Seen, thick: f32, light: f32, t: f32, is_cloud: f32) -> Seen {
    let weight = seen.through * (1.0 - exp(-thick));
    return Seen(
        seen.light + weight * light,
        seen.distance + weight * t * 0.001,
        seen.cloud + weight * is_cloud,
        seen.through * exp(-thick),
    );
}

fn march_fog(ray: Ray, seen_in: Seen) -> Seen {
    var seen = seen_in;
    let end = min(ray.surface, FOG_FARTHEST);
    var t = 0.0;
    // Far enough into the light to tell the lit side of a billow.
    let toward = air.light.xyz * 14.0;
    for (var i = 0u; i < FOG_STEPS; i = i + 1u) {
        if t >= end || seen.through < 0.02 {
            break;
        }
        let fine = 2.0 + t * 0.035;
        let here = ray.origin + ray.dir * (t + fine * 0.5);
        let lie = fog_lie(here.xz);
        let over = height_along(ray, t + fine * 0.5) - lie.ground;
        let top = lie.deep * 1.5 + 1.0;
        if over > top {
            // Over it all: on to where the fog could next be met.
            t = t + max(fine, (over - top) / (max(-ray.dir.y, 0.0) + 0.35));
            continue;
        }
        let step = min(fine, end - t);
        if lie.deep > 0.3 {
            let p = vec3<f32>(here.x, over, here.z) + air.fog.xyz;
            let near = clamp(1.5 - fine / 60.0, 0.0, 1.0);
            var n = carried_noise(p, lie.run, lie.rate, FAR_FOG_BLOCK, fine).x;
            if near > 0.0 {
                let close = carried_noise(p * vec3<f32>(1.0, 1.7, 1.0), lie.run, lie.rate,
                    FOG_BLOCK, fine);
                n = mix(n, n * 0.35 + close.x * 0.5 + close.y * 0.15, near);
            }
            // Billows stand out of its top, and hollows sink into it.
            let deep = lie.deep * (0.35 + 1.15 * n);
            let up = over / max(deep, 0.1);
            let body = (1.0 - smoothstep(0.45, 1.0, up)) * (0.12 + 1.5 * n * n)
                * clamp(lie.deep / 5.0, 0.0, 1.0);
            if body > 0.003 {
                // Lit from over its top, and from the side a billow faces.
                let above = max(deep - over, 0.0) / max(air.light.y, 0.25);
                var light = exp(-above * air.fog.w * 1.1);
                let beside = noise(p + toward * 9.0, FAR_FOG_BLOCK, fine).x;
                light = light * (0.45 + 0.8 * n) + (n - beside) * 0.8 * (1.0 - near);
                if near > 0.0 {
                    let close = noise(p * vec3<f32>(1.0, 1.7, 1.0) + toward, FOG_BLOCK, fine).x;
                    light = light + (n - close) * 1.1 * near;
                }
                seen = meet(seen, body * air.fog.w * step, clamp(light, 0.0, 1.0),
                    t + step * 0.5, 0.0);
            }
        }
        t = t + step;
    }
    return seen;
}

// The clouds' thickness over `xz`, 0 to 1.
fn cover_over(xz: vec2<f32>) -> f32 {
    if air.cover_at.w < 0.5 {
        return 0.0;
    }
    let uv = (xz + air.cover_at.xy) * air.cover_at.z + vec2<f32>(0.5);
    let c = textureSampleLevel(cover_tex, held, uv, 0.0).r;
    let edge = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
    return max(smoothstep(air.cover.x, air.cover.y, c), air.cover.z) * clamp(edge * 12.0, 0.0, 1.0);
}

struct Summit {
    cloud: f32,
    height: f32,
    wind: vec2<f32>,
    rate: f32,
    // How far up and down from its middle the thickest of it reaches.
    deep: f32,
}

// The cloud the mountains have raised over `xz`.
fn summit_over(xz: vec2<f32>) -> Summit {
    let part = within(xz, 1u);
    if part > 0.0 {
        let m = map_at(xz, 1u, 3u);
        if part >= 1.0 {
            return Summit(m.x, m.y + air.grid_levels.y, m.zw, air.grids[1].w,
                NEAR_SUMMITS);
        }
        let n = map_at(xz, 2u, 4u);
        return Summit(mix(n.x, m.x, part),
            mix(n.y + air.grid_levels.z, m.y + air.grid_levels.y, part), m.zw, air.grids[1].w,
            mix(FAR_SUMMITS, NEAR_SUMMITS, part));
    }
    let m = map_at(xz, 2u, 4u);
    return Summit(m.x * within(xz, 2u), m.y + air.grid_levels.z, m.zw, air.grids[2].w,
        FAR_SUMMITS);
}

// How thick the cloud is at `p`, `high` above the sea, 0 to 1. `finely` adds
// the wisps, which a look toward the light does without. y: how full its billow
// is there, z: how thick the clouds are over that place, both 0 to 1.
fn cloud_at(p: vec3<f32>, high: f32, step: f32, finely: bool) -> vec3<f32> {
    var body = 0.0;
    var cover = 1.0;
    let up = (high - air.deck.x) / air.deck.y;
    let place = vec3<f32>(p.x, high, p.z);
    var n = vec2<f32>(0.5);
    if up > -0.12 && up < 1.0 {
        let blown = place + vec3<f32>(air.cover_at.x, 0.0, air.cover_at.y);
        // Read from a little aside, further the higher it is: the cover is a
        // map, and its shapes would stand up out of it like walls.
        let aside = (noise(blown.zyx + vec3<f32>(911.0), CLOUD_BLOCK * 0.5, step).xy
            - vec2<f32>(0.5)) * (500.0 + 900.0 * max(up, 0.0));
        cover = cover_over(p.xz + aside);
        if cover > 0.0 {
            n = noise(blown, CLOUD_BLOCK * 0.5, step);
            // A flat foot, a little ragged, and a round top, as high as the
            // cloud is thick.
            let foot = smoothstep(-0.1, 0.04, up - (n.x - 0.5) * 0.16);
            let round = up / (0.25 + 0.75 * cover);
            let shape = foot * clamp(cover * 1.3 - round * round * 0.9, 0.0, 1.0);
            body = clamp((shape - (1.0 - n.x) * 0.6) / 0.35, 0.0, 1.0);
        }
    }
    if air.deck.w > 0.0 && high < air.rain.w {
        let summit = summit_over(p.xz);
        if summit.cloud > 0.01 {
            let half_deep = summit.deep * (0.2 + 0.8 * summit.cloud);
            let off = (high - summit.height) / half_deep;
            if abs(off) < 1.0 {
                let block = select(CLOUD_WISPS, CLOUD_BLOCK * 0.5, summit.deep > 600.0);
                let at = place + air.fog.xyz;
                var m = carried_noise(at, summit.wind, summit.rate, block, step);
                m.x = m.x * 0.65 + carried_noise(at, summit.wind, summit.rate, block * 0.25, step).x
                    * 0.35;
                m.x = clamp((m.x - 0.5) * 1.8 + 0.5, 0.0, 1.0);
                let shape = smoothstep(0.0, 0.5, summit.cloud) * (1.0 - off * off);
                let raised = clamp((shape - (1.0 - m.x) * 1.3) / 0.35, 0.0, 1.0) * 0.7;
                if raised > body {
                    body = raised;
                    n = m;
                }
            }
        }
    }
    if finely && body > 0.0 && body < 0.95 && step < 500.0 {
        let blown = place + vec3<f32>(air.cover_at.x, 0.0, air.cover_at.y);
        let wisps = noise(blown, CLOUD_WISPS, step).y;
        body = clamp(body - (1.0 - wisps) * 0.3 * (1.0 - body), 0.0, 1.0);
    }
    return vec3<f32>(body, n.x, cover);
}

// Rain or snow hanging under the thick of the clouds, at `p`.
fn curtain_at(p: vec3<f32>, high: f32, step: f32) -> f32 {
    let under = air.deck.x - high;
    if under <= -100.0 {
        return 0.0;
    }
    let shed = p.xz - air.rain.xy * under;
    let cover = cover_over(shed);
    if cover <= 0.0 {
        return 0.0;
    }
    let streaks = noise(vec3<f32>(shed.x + air.cover_at.x, (high + air.rain.z) * 0.12,
        shed.y + air.cover_at.y), RAIN_BLOCK, step).x;
    return smoothstep(0.5, 0.75, cover * 0.45 + streaks * 0.55);
}

fn march_clouds(ray: Ray, seen_in: Seen) -> Seen {
    var seen = seen_in;
    let is_deck = air.cover_at.w > 0.5;
    let rains = is_deck && air.deck.z > 0.0;
    let raised = air.deck.w > 0.0 && air.rain.w > 0.0;
    if !is_deck && !raised {
        return seen;
    }
    // The heights any of it is between.
    let foot = air.deck.x - 0.12 * air.deck.y;
    var ceiling = 0.0;
    if is_deck {
        ceiling = air.deck.x + air.deck.y;
    }
    if raised {
        ceiling = max(ceiling, air.rain.w);
    }
    let end = min(ray.surface, CLOUD_FARTHEST);
    var t = 0.0;
    if !rains && ray.origin.y < foot {
        if ray.dir.y < -0.02 {
            return seen;
        }
        // Up to where it begins, by the planet's curve as well as the slope.
        let bend = max(1.0 - ray.dir.y * ray.dir.y, 1e-6) / PLANET_DIAMETER;
        let climb = foot - ray.origin.y;
        t = (-ray.dir.y + sqrt(ray.dir.y * ray.dir.y + 4.0 * bend * climb)) / (2.0 * bend);
    } else if ray.origin.y > ceiling {
        if ray.dir.y >= 0.0 {
            return seen;
        }
        t = (ray.origin.y - ceiling) / -ray.dir.y;
    }
    // Long steps through the open air. Where one meets cloud it is taken back,
    // and short ones feel their way in, until it is open again.
    var close = 0u;
    let is_closed = select(0.0, 1.0, air.cover.z > 0.0);
    for (var i = 0u; i < CLOUD_STEPS; i = i + 1u) {
        if t >= end || seen.through < 0.02 {
            break;
        }
        let long = max(60.0, t * 0.03);
        let short = max(18.0, t * 0.008);
        let step = min(select(long, short, close > 0u), end - t);
        let middle = t + step * 0.5;
        let here = ray.origin + ray.dir * middle;
        let high = height_along(ray, middle);
        if high > ceiling && ray.dir.y > 0.0 {
            break;
        }
        // Gone little by little at the end of what is drawn.
        // And not before the eye: a party on a mountain is not blinded by it.
        let far = (1.0 - smoothstep(0.7, 1.0, middle / CLOUD_FARTHEST))
            * smoothstep(CLOUD_NEAREST, CLOUD_NEAREST * 6.0, middle);
        let cloud = cloud_at(here, high, short, true);
        let body = cloud.x * far;
        if body > 0.0 && close == 0u {
            close = CLOUD_CLOSE;
            t = max(t - long * 0.5, 0.0);
            continue;
        }
        t = t + step;
        if body > 0.004 {
            close = CLOUD_CLOSE;
            // How much cloud is on the way to the light.
            let a = air.light.xyz * 120.0;
            let b = air.light.xyz * 420.0;
            let shade = cloud_at(here + a, high + a.y, long, false).x * 220.0
                + cloud_at(here + b, high + b.y, long, false).x * 480.0;
            let up = clamp((high - air.deck.x) / air.deck.y, 0.0, 1.0);
            var light = exp(-shade * air.cover.w * 0.5) * (0.15 + 1.15 * cloud.y) + 0.12 * up;
            // No sun gets under a closed deck. What light there is comes
            // through where it is thin, and its billows hang down dark.
            if is_closed > 0.0 {
                let blown = vec3<f32>(here.x + air.cover_at.x, high, here.z + air.cover_at.y);
                let rags = noise(blown, CLOUD_WISPS, short).x;
                light = light + (1.0 - cloud.z) * 1.1 + (0.6 - cloud.y) * 2.0
                    + (0.5 - rags) * 1.2;
            }
            seen = meet(seen, body * air.cover.w * step, clamp(light, 0.0, 1.0), middle, 1.0);
        } else if close > 0u {
            close = close - 1u;
        }
        if rains && high < air.deck.x + 100.0 {
            // The drops close by are drawn one by one (`rainfall.rs`).
            let falls = curtain_at(here, high, long) * far
                * smoothstep(RAIN_NEAREST, RAIN_NEAREST * 5.0, middle);
            if falls > 0.0 {
                let low = clamp((air.deck.x - high) / 900.0, 0.0, 1.0);
                seen = meet(seen, falls * air.deck.z * step, 0.08 + 0.3 * low, middle, 1.0);
            }
        }
    }
    return seen;
}

@fragment
fn volumes_fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    // The one of the canvas's pixels under this texel that it stands for.
    let p = min(vec2<i32>(in.position.xy) * 2 + vec2<i32>(1), dims - vec2<i32>(1));
    let ray = pixel_ray(p, dims, textureLoad(depth_tex, p, 0));
    var seen = Seen(0.0, 0.0, 0.0, 1.0);
    if air.fog.w > 0.0 {
        seen = march_fog(ray, seen);
    }
    seen = march_clouds(ray, seen);
    return vec4<f32>(seen.light, 1.0 - seen.through, seen.distance, seen.cloud);
}
