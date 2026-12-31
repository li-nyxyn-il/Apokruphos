// How a blade of grass stands, for every pass that draws one: put after
// grass.wesl for the depth and the colour, and after surface_id.wesl for the
// surface ID. All three must agree to the last bit, or a blade shows holes.

// Mirrored by `GrassWind` in meadow.rs.
struct GrassWind {
    // xyz: the eye, in the view's floating-origin metres; w: the angle a canvas
    // pixel covers, in radians.
    eye: vec4<f32>,
    // xy: how far the wind pushes the tip of a blade a metre tall, east and
    // south; z: how far it shivers; w: how far off the grass reaches, in metres.
    push: vec4<f32>,
    // Where the two gusts and the shiver are in their waves, in radians.
    phases: vec4<f32>,
    // xy: the floating origin, in metres, on the square the waves repeat over.
    origin: vec4<f32>,
}

const SWAY_TAU: f32 = 6.2831853;
// Half a blade's width at its foot, in metres, and the fewest canvas pixels
// that is drawn as. Thinner, and it would come and go as the view moves.
const BLADE_HALF: f32 = 0.022;
const BLADE_PIXELS: f32 = 0.62;
// The waves of the wind, in whole waves over the square they repeat on, so that
// moving the floating origin never moves them.
const WAVE_SQUARE: f32 = 256.0;
const GUST: vec2<f32> = vec2<f32>(9.0, 6.0);
const EDDY: vec2<f32> = vec2<f32>(-17.0, 23.0);
const SHIVER: vec2<f32> = vec2<f32>(71.0, 53.0);
// The nearest blades to go do so this share of the reach off.
const FIRST_TO_GO: f32 = 0.22;

// Where a corner of a blade is. `rest` is where it is on a still blade as thin
// as a line. `blade` is how far to the side of that line it is, in half widths,
// how high over the foot, and two draws of the blade's own from 0 to 1: the
// first decides how far off it is still drawn.
fn blade_corner(rest: vec3<f32>, blade: vec4<f32>, wind: GrassWind) -> vec3<f32> {
    let foot = rest - vec3<f32>(0.0, blade.y, 0.0);
    let to_eye = wind.eye.xyz - foot;
    let away = length(to_eye);
    // Blades go one after another with distance, each sinking into the ground,
    // so there is no edge to see.
    let last = wind.push.w * mix(FIRST_TO_GO, 1.0, blade.z);
    let grown = clamp((last - away) / (0.22 * last), 0.0, 1.0);
    let up = blade.y * grown;

    let at = (foot.xz + wind.origin.xy) * (SWAY_TAU / WAVE_SQUARE);
    let own = blade.w * SWAY_TAU;
    let gust = 0.55
        + 0.33 * sin(dot(at, GUST) - wind.phases.x)
        + 0.2 * sin(dot(at, EDDY) - wind.phases.y);
    let shiver = wind.push.z * sin(dot(at, SHIVER) + own - wind.phases.z);
    let lean = vec2<f32>(cos(own), sin(own));
    // The higher up, the more it gives.
    let bend = (lean * 0.55 + wind.push.xy * gust + vec2<f32>(lean.y, -lean.x) * shiver)
        * up * up;

    // It turns its flat side to the eye, give or take, so none is edge on.
    let flat_side = normalize(vec2<f32>(to_eye.z, -to_eye.x) + vec2<f32>(0.0001, 0.0));
    let skew = (blade.w - 0.5) * 1.1;
    let turned = vec2<f32>(
        flat_side.x * cos(skew) - flat_side.y * sin(skew),
        flat_side.x * sin(skew) + flat_side.y * cos(skew),
    );
    let half_width = max(BLADE_HALF, BLADE_PIXELS * wind.eye.w * away);
    let side = turned * (blade.x * half_width * min(grown * 4.0, 1.0));

    // What it gives to the side it loses in height.
    let drop = min(dot(bend, bend) / max(up, 0.01) * 0.5, up * 0.6);
    return foot + vec3<f32>(bend.x + side.x, up - drop, bend.y + side.y);
}
