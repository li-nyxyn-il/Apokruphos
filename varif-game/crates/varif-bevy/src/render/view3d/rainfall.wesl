// Rain and snow near the camera (step H2). Each vertex works out its drop's
// place from the drop's number alone, so nothing is stored or uploaded but
// the uniform. Drawn over the EFFECTS target, premultiplied, and hidden
// where the surface is nearer. `rainfall.rs` mirrors `drop_at` on the CPU.

struct RainUniform {
    clip_from_world: mat4x4<f32>,
    // xyz: the camera.
    eye: vec4<f32>,
    // xyz: the low corner of the box the drops fall in.
    corner: vec4<f32>,
    // xyz: how far they have fallen, less whole boxes; w: the flakes' sway,
    // in radians.
    fallen: vec4<f32>,
    // xyz: from the head of a rain streak to its tail, in metres; zero for
    // snow. w: how much a drop covers.
    streak: vec4<f32>,
    tone: vec4<f32>,
    // xyz: a lamp; w: how far it reaches.
    lamps: array<vec4<f32>, 4>,
    lamp_colour: vec4<f32>,
    lamp_count: u32,
    // 1 for snow, 0 for rain.
    snow: u32,
}

@group(0) @binding(0)
var<uniform> rain: RainUniform;
@group(0) @binding(1)
var depth_tex: texture_depth_2d;

const BOX: vec3<f32> = vec3<f32>(32.0, 24.0, 32.0);
const FADE_FROM: f32 = 14.0;
const FADE_TO: f32 = 26.0;
const NEAREST: f32 = 0.5;
const SWAY: f32 = 0.25;
const FLAKE: f32 = 0.045;

struct Drop {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) colour: vec4<f32>,
}

fn hash_u32(v_in: u32) -> u32 {
    var v = v_in;
    v = (v ^ (v >> 16u)) * 0x7feb352du;
    v = (v ^ (v >> 15u)) * 0x846ca68bu;
    return v ^ (v >> 16u);
}

fn unit(v: u32) -> f32 {
    return f32(hash_u32(v) & 0xffffu) / 65536.0;
}

// Where drop `i` is: a place of its own in the box, moved by how far they
// have all fallen, and brought back into the box round the camera.
fn drop_at(i: u32) -> vec3<f32> {
    let home = vec3<f32>(unit(i * 4u + 1u), unit(i * 4u + 2u), unit(i * 4u + 3u));
    var p = rain.corner.xyz + fract(home + (rain.fallen.xyz - rain.corner.xyz) / BOX) * BOX;
    if rain.snow == 1u {
        let turn = rain.fallen.w + unit(i * 4u) * 6.2831853;
        p = p + vec3<f32>(sin(turn), 0.0, cos(turn)) * SWAY;
    }
    return p;
}

@vertex
fn rain_vertex(@builtin(vertex_index) index: u32) -> Drop {
    var out: Drop;
    // Out of sight unless it turns out to show.
    out.position = vec4<f32>(2.0, 2.0, 0.5, 1.0);
    let p = drop_at(index / 6u);
    let away = distance(p, rain.eye.xyz);
    let head = rain.clip_from_world * vec4<f32>(p, 1.0);
    let tail = rain.clip_from_world * vec4<f32>(p + rain.streak.xyz, 1.0);
    if away > FADE_TO || head.w < NEAREST || tail.w < NEAREST {
        return out;
    }
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let at = corners[index % 6u];
    let half_size = vec2<f32>(textureDimensions(depth_tex)) * 0.5;
    let start = (head.xy / head.w + 1.0) * half_size;
    let finish = (tail.xy / tail.w + 1.0) * half_size;
    var pixel: vec2<f32>;
    var end = head;
    if rain.snow == 1u {
        // A square of whole pixels, six at most however near.
        let scale = length(vec3<f32>(rain.clip_from_world[0].y, rain.clip_from_world[1].y,
            rain.clip_from_world[2].y)) * half_size.y;
        let side = clamp(round(FLAKE * scale / head.w), 1.0, 6.0);
        pixel = floor(start - vec2<f32>(side * 0.5)) + at * side;
    } else {
        // A line a pixel wide, and never shorter than one.
        var along = finish - start;
        let long = length(along);
        along = select(vec2<f32>(0.0, 1.0), along / max(long, 1e-4), long > 1e-4);
        let side = vec2<f32>(-along.y, along.x);
        pixel = start + along * at.y * max(long, 1.0) + side * (at.x - 0.5);
        if at.y > 0.5 {
            end = tail;
        }
    }
    out.position = vec4<f32>((pixel / half_size - 1.0) * end.w, end.z, end.w);
    var light = rain.tone.rgb;
    for (var i = 0u; i < min(rain.lamp_count, 4u); i = i + 1u) {
        let lamp = rain.lamps[i];
        let near = max(1.0 - distance(p, lamp.xyz) / lamp.w, 0.0);
        light = light + rain.lamp_colour.rgb * near * near;
    }
    let cover = rain.streak.w * clamp((FADE_TO - away) / (FADE_TO - FADE_FROM), 0.0, 1.0);
    out.colour = vec4<f32>(light * cover, cover);
    return out;
}

@fragment
fn rain_fragment(in: Drop) -> @location(0) vec4<f32> {
    // Nearer is greater. Nothing is drawn over a surface in front of it.
    if in.position.z < textureLoad(depth_tex, vec2<i32>(in.position.xy), 0) {
        discard;
    }
    return in.colour;
}
