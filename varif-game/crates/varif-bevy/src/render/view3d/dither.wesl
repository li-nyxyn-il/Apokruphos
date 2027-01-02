
// --- Picking between two grounds, and through shallow water, texel by world
// texel. Put after surface.wesl and surface_id.wesl, which must pick alike.
// Mirrored in surface/mod.rs. ---

// A water vertex tells its depth from here, in metres, over a span of: the land
// at a shore stands over the water. Mirrored in terrain/mod.rs.
const DEPTH_FROM: f32 = -1.0;
const DEPTH_SPAN: f32 = 4.0;
// What a whole share adds to a vertex's base step.
const SHARE_SPAN: f32 = 0.75;
// From how many world texels a canvas pixel covers a pattern runs into an even
// mix, and by how many it has: any finer, it would flicker as the view moves.
const DITHER_BLUR: vec2<f32> = vec2<f32>(0.6, 1.4);

// The place of world texel `at` in a 4 by 4 ordered pattern, 0 to 1.
fn bayer(at: vec2<i32>) -> f32 {
    var order = array<f32, 16>(
        0.0, 8.0, 2.0, 10.0,
        12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0,
        15.0, 7.0, 13.0, 5.0,
    );
    let place = at & vec2<i32>(3);
    return (order[place.y * 4 + place.x] + 0.5) / 16.0;
}

// How much of a pattern has run into an even mix, for a canvas pixel that covers
// `texels` world texels.
fn dither_blur(texels: f32) -> f32 {
    return smoothstep(DITHER_BLUR.x, DITHER_BLUR.y, texels);
}

// How much of a texel shows the second of two things, when `share` of the ground
// round it does: all or nothing close to, and `share` far off.
fn dithered(share: f32, at: vec2<i32>, blur: f32) -> f32 {
    let held = clamp(share, 0.0, 1.0);
    return mix(select(0.0, 1.0, held > bayer(at)), held, blur);
}

// The share a vertex packed beside its base step, and the step.
fn share_of(packed: f32) -> vec2<f32> {
    let step = floor(packed + 0.01);
    return vec2<f32>(clamp((packed - step) / SHARE_SPAN, 0.0, 1.0), step);
}

// Whether water `depth` metres deep hides what is under it at a texel. `look` is
// PixelBaseUniform's `water`. Where the pattern is too fine to see, all does.
fn water_hides(look: vec4<f32>, depth: f32, at: vec2<i32>, blur: f32) -> bool {
    if depth <= 0.0 {
        // The land at the shore stands over it.
        return look.z > 0.5 || blur >= 0.5;
    }
    if look.z > 0.5 {
        return true;
    }
    let hidden = clamp((depth - look.x) / (look.y - look.x), 0.0, 1.0);
    return max(hidden, blur) > bayer(at);
}
