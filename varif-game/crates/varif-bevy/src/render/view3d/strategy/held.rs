//! The travel map held in the player's hands (Casimir, 27 Dec 2026: "I
//! should have a map item that I can hold and plan travel from, and it
//! should function like the current strategic map").
//!
//! - **One map.** The sheet shows what the painted parchment shows, drawn by
//!   the [`ParchmentCamera`] into an image of its own, so panning, zooming,
//!   picking and every mark on [`PARCHMENT_LAYER`] work the same in the
//!   hands as they do over the whole screen. Marks for armies would go on
//!   that layer too.
//! - **Held.** While the party stands on the ground the sheet comes up from
//!   below, between two gloved hands, with the world still going on round it
//!   ([`StrategyView::held`]). The view eases to the player's own eyes,
//!   looking a little down. As in a talk or a look at the stars
//!   ([`super::super::talk::Looking`]) the camera rig is never touched.
//! - **Close to.** While the party travels there is no ground to stand on,
//!   and the sheet comes up close until it fills the canvas. It goes back
//!   between the hands once the party stands somewhere again.
//!
//! The sheet is laid over the pixel canvas in the canvas's own art pixels,
//! and cut off at its edges.

use super::*;
use crate::game::level::ActiveBubble;
use crate::render::camera::{canvas_image, CanvasSprite, SCREEN_LAYER};
use crate::render::palette::LightMode;
use crate::render::strategic::rgba;
use crate::render::view3d::params::GroundView;
use crate::render::view3d::rig::{feet_height, CameraRig, RigMode};
use crate::render::view3d::sky_light::SkyLight;

/// How much of the map shows between the hands, in canvas pixels.
/// PLACEHOLDER.
pub const HELD_SIZE: Vec2 = Vec2::new(460.0, 250.0);

/// How long the sheet takes to come up or go down, and to come close or go
/// back, in seconds. PLACEHOLDER.
pub const RISE_SECONDS: f32 = 0.35;

/// How far down the player looks while holding it, in degrees. PLACEHOLDER.
pub const HELD_PITCH: f32 = 14.0;

/// The longest the sheet waits, close to, for the ground behind it to be
/// built, in seconds. PLACEHOLDER.
pub const GROUND_WAIT_SECONDS: f32 = 2.0;

/// The paper round the map, in canvas pixels.
const BORDER: u32 = 8;

/// The hands' picture, and where the sheet's side and foot cross it.
const HAND_SIZE: UVec2 = UVec2::new(110, 190);
const HAND_ON_SHEET: Vec2 = Vec2::new(66.0, 104.0);

/// Just before the canvas, and behind all the text.
const SHEET_Z: f32 = -9.0;

/// Paper, as sRGB: a little paler than the painted map's land.
const PAPER: [u8; 3] = [208, 198, 134];

/// The same, for what lies past the painted map's edge.
pub(super) const PAPER_COLOUR: Color = Color::srgb(208.0 / 255.0, 198.0 / 255.0, 134.0 / 255.0);

/// How far up the sheet is, and how close.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct HeldMap {
    /// 0 when it is put away, 1 when it is up.
    rise: f32,
    /// 0 between the hands, 1 when it fills the canvas.
    close: f32,
    /// How long it has waited for the ground.
    waited: f32,
}

/// Slow at both ends.
fn eased(share: f32) -> f32 {
    share * share * (3.0 - 2.0 * share)
}

impl HeldMap {
    /// True while any of the sheet may be seen.
    pub fn shows(&self) -> bool {
        self.rise > 0.0
    }

    /// Lets `seconds` pass with the sheet wanted `up`, or `close` to; back
    /// from close to it goes only over `ground` that is there to see.
    fn follow(&mut self, up: bool, close: bool, ground: bool, seconds: f32) {
        let step = seconds / RISE_SECONDS;
        if close {
            // One that is not up yet comes up as it will be.
            self.close = if self.shows() { self.close + step } else { 1.0 };
            self.waited = 0.0;
        } else if self.close > 0.0 {
            self.waited += seconds;
            if ground || self.waited > GROUND_WAIT_SECONDS {
                self.close -= step;
            }
        }
        self.close = self.close.clamp(0.0, 1.0);
        self.rise = (self.rise + if up { step } else { -step }).clamp(0.0, 1.0);
        if !self.shows() {
            self.close = 0.0;
        }
    }

    /// The part of the map that shows, in canvas pixels: always centred on
    /// the canvas, and of even size so that its middle falls between pixels
    /// as the canvas's does.
    pub fn size(&self, canvas: UVec2) -> Vec2 {
        let canvas = canvas.as_vec2();
        let size = HELD_SIZE.min(canvas).lerp(canvas, eased(self.close));
        (size / 2.0).round() * 2.0
    }

    /// How far below its place it still is, in canvas pixels.
    fn slide(&self, canvas: UVec2) -> f32 {
        let way = (canvas.as_vec2().y + self.size(canvas).y) / 2.0 + BORDER as f32;
        ((1.0 - eased(self.rise)) * way).round()
    }

    /// Whether the canvas pixel `at` is on the map, once it is up.
    pub fn holds(&self, at: Vec2, canvas: UVec2) -> bool {
        let from_centre = (at - canvas.as_vec2() / 2.0).abs();
        self.rise == 1.0 && from_centre.cmple(self.size(canvas) / 2.0).all()
    }

    /// The view `below`, a rig and its field of view in degrees, with the
    /// player looking at the sheet. In their own eyes it is
    /// `first_person_fov` wide.
    pub fn over(&self, below: (CameraRig, f32), first_person_fov: f32) -> (CameraRig, f32) {
        if !self.shows() {
            return below;
        }
        let share = eased(self.rise);
        let (rig, fov) = below;
        let seen = CameraRig {
            mode: if share < 0.5 {
                rig.mode
            } else {
                RigMode::FirstPerson
            },
            pitch: rig.pitch + (HELD_PITCH - rig.pitch) * share,
            ..rig
        };
        (seen, fov + (first_person_fov - fov) * share)
    }
}

/// Moves the sheet to where the player wants it, and looks at the party's
/// place on it as it comes up.
pub(crate) fn move_the_sheet(
    time: Res<Time>,
    mut strategy: ResMut<StrategyView>,
    game: Option<Res<GameWorld>>,
    spots: Option<Res<StrategySpots>>,
    view: GroundView,
    mut held: ResMut<HeldMap>,
    mut was_up: Local<bool>,
) {
    let up = strategy.open();
    if up && !*was_up {
        if let (Some(game), Some(spots)) = (game, spots) {
            let roads = view.ground.as_deref().map(|g| &g.gen.roads);
            strategy.centre = clamp_map(party_map_point(&game.0, &spots, roads));
        }
    }
    *was_up = up;
    let ground = (view.stream.as_deref())
        .zip(view.focus.as_deref())
        .is_some_and(|(stream, focus)| feet_height(stream, focus).is_some());
    let mut next = *held;
    next.follow(
        up && strategy.parchment,
        strategy.active && strategy.parchment,
        // The focus is a frame behind a party that has just come down.
        ground && next.waited > 0.0,
        time.delta_secs(),
    );
    held.set_if_neq(next);
}

/// Puts the map away when a fight or a talk begins, which need the hands.
pub(crate) fn drop_the_map(
    game: Option<Res<GameWorld>>,
    bubble: Option<Res<ActiveBubble>>,
    map_open: Option<ResMut<MapOpen>>,
) {
    let (Some(game), Some(bubble), Some(mut open)) = (game, bubble, map_open) else {
        return;
    };
    let engaged = game.0.conversation.is_some() || game.0.fight.is_some();
    if engaged && bubble.is_dropped_in() {
        open.set_if_neq(MapOpen(false));
    }
}

/// The picture the parchment camera draws and the sheet shows.
#[derive(Resource, Clone, Debug)]
pub struct SheetImage(pub Handle<Image>);

/// A part of the sheet as it is laid over the canvas.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SheetPart {
    Map,
    /// The paper's edge round one corner, to the middle of each side.
    Corner {
        right: bool,
        foot: bool,
    },
    /// Where it was folded: down it at this many quarters across, or across
    /// its middle for 0.
    Crease(u8),
    Hand {
        right: bool,
    },
}

/// Spawns the sheet, put away, for a canvas of `canvas` and gives the image
/// its map is drawn to.
pub(super) fn spawn_the_sheet(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    canvas: UVec2,
    guard: CanvasGuard,
) -> Handle<Image> {
    let map = images.add(canvas_image(guard.image_size(canvas)));
    commands.insert_resource(SheetImage(map.clone()));
    let mut part = |part: SheetPart, sprite: Sprite, up: f32| {
        commands.spawn((
            sprite,
            Transform::from_xyz(0.0, 0.0, SHEET_Z + up),
            Visibility::Hidden,
            RenderLayers::layer(SCREEN_LAYER),
            part,
        ));
    };
    part(SheetPart::Map, Sprite::from_image(map.clone()), 0.0);
    for quarter in 0..4 {
        let fold = Sprite::from_color(Color::NONE, Vec2::ONE);
        part(SheetPart::Crease(quarter), fold, 0.1);
    }
    for (right, foot) in [(false, false), (true, false), (false, true), (true, true)] {
        let edge = images.add(paper_corner(canvas / 2 + BORDER, right, foot));
        let sprite = Sprite::from_image(edge);
        part(SheetPart::Corner { right, foot }, sprite, 0.2);
    }
    for right in [false, true] {
        let hand = Sprite::from_image(images.add(hand_picture(right)));
        part(SheetPart::Hand { right }, hand, 0.3);
    }
    map
}

/// Where a part lies on the canvas and which pixels of its picture show,
/// both from the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Laid {
    at: Rect,
    from: Vec2,
}

impl Laid {
    /// Cut off at the edges of a canvas of `canvas`; `None` when nothing is
    /// left.
    fn cut(self, canvas: UVec2) -> Option<Laid> {
        let at = self
            .at
            .intersect(Rect::from_corners(Vec2::ZERO, canvas.as_vec2()));
        let from = self.from + (at.min - self.at.min);
        (at.width() > 0.0 && at.height() > 0.0).then_some(Laid { at, from })
    }
}

/// Where `part` lies with the sheet as `held` has it.
fn lay(part: SheetPart, held: &HeldMap, canvas: UVec2, guard: CanvasGuard) -> Laid {
    let size = held.size(canvas);
    let sheet = Rect::from_center_size(canvas.as_vec2() / 2.0 + Vec2::Y * held.slide(canvas), size);
    let border = BORDER as f32;
    let (at, from) = match part {
        SheetPart::Map => {
            let picture = guard.image_size(canvas).as_vec2();
            (sheet, (picture - size) / 2.0)
        }
        SheetPart::Crease(0) => {
            let y = sheet.center().y;
            let at = Rect::new(sheet.min.x, y, sheet.max.x, y + 1.0);
            (at, Vec2::ZERO)
        }
        SheetPart::Crease(quarter) => {
            let x = (sheet.min.x + size.x * f32::from(quarter) / 4.0).round();
            let at = Rect::new(x, sheet.min.y, x + 1.0, sheet.max.y);
            (at, Vec2::ZERO)
        }
        SheetPart::Corner { right, foot } => {
            let picture = (canvas / 2 + BORDER).as_vec2();
            let shown = size / 2.0 + border;
            let far = Vec2::new(f32::from(u8::from(right)), f32::from(u8::from(foot)));
            let min = sheet.min - border + far * shown;
            let at = Rect::from_corners(min, min + shown);
            (at, far * (picture - shown))
        }
        SheetPart::Hand { right } => {
            let hand = HAND_SIZE.as_vec2();
            let x = if right {
                sheet.max.x - hand.x + HAND_ON_SHEET.x
            } else {
                sheet.min.x - HAND_ON_SHEET.x
            };
            let min = Vec2::new(x, sheet.max.y - HAND_ON_SHEET.y);
            (Rect::from_corners(min, min + hand), Vec2::ZERO)
        }
    };
    Laid { at, from }
}

/// The light the paper is read by. PLACEHOLDER colours: dimmer at night,
/// never too dark to read.
fn paper_light(mode: LightMode) -> Color {
    match mode {
        LightMode::Day => Color::WHITE,
        LightMode::Golden => Color::srgb(1.0, 0.9, 0.78),
        LightMode::Overcast => Color::srgb(0.9, 0.92, 0.94),
        LightMode::Night => Color::srgb(0.6, 0.62, 0.74),
    }
}

/// Which sprites are the sheet's and not the canvas.
type SheetFilter = (With<SheetPart>, Without<CanvasSprite>);

/// What [`draw_the_sheet`] changes of each part.
type SheetData = (
    &'static SheetPart,
    &'static mut Sprite,
    &'static mut Transform,
    &'static mut Visibility,
);

/// Lays the sheet over the canvas where it is now.
pub(crate) fn draw_the_sheet(
    held: Res<HeldMap>,
    sky: Option<Res<SkyLight>>,
    size: Res<CanvasSize>,
    guard: Res<CanvasGuard>,
    canvas: Query<(&Sprite, &Transform), With<CanvasSprite>>,
    mut parts: Query<SheetData, SheetFilter>,
) {
    let Ok((shown, middle)) = canvas.single() else {
        return;
    };
    let canvas = size.0;
    // Logical pixels to an art pixel, as the canvas is shown.
    let scale = shown.custom_size.map_or(1.0, |s| s.x / canvas.x as f32);
    let light = paper_light(sky.map_or(LightMode::Day, |sky| sky.mode));
    for (part, mut sprite, mut transform, mut visibility) in &mut parts {
        let laid = lay(*part, &held, canvas, *guard)
            .cut(canvas)
            .filter(|_| held.shows());
        let Some(Laid { at, from }) = laid else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        let mut wanted = sprite.clone();
        wanted.custom_size = Some(at.size() * scale);
        if let SheetPart::Crease(_) = part {
            // Close to, the folds are out of the way.
            wanted.color = Color::srgba(0.25, 0.2, 0.08, 0.22 * (1.0 - eased(held.close)));
        } else {
            wanted.color = light;
            wanted.rect = Some(Rect::from_corners(from, from + at.size()));
        }
        if (sprite.custom_size, sprite.color, sprite.rect)
            != (wanted.custom_size, wanted.color, wanted.rect)
        {
            *sprite = wanted;
        }
        let from_middle = at.center() - canvas.as_vec2() / 2.0;
        let place = middle.translation.truncate() + from_middle * Vec2::new(scale, -scale);
        let place = place.extend(transform.translation.z);
        if transform.translation != place {
            transform.translation = place;
        }
    }
}

// --- The pictures ------------------------------------------------------------

/// Draws a picture of `size` from what each pixel is; `None` is clear.
fn picture(size: UVec2, pixel: impl Fn(u32, u32) -> Option<[u8; 3]>) -> Image {
    let mut bytes = Vec::with_capacity((size.x * size.y * 4) as usize);
    for y in 0..size.y {
        for x in 0..size.x {
            match pixel(x, y) {
                Some([r, g, b]) => bytes.extend([r, g, b, 255]),
                None => bytes.extend([0; 4]),
            }
        }
    }
    rgba(size, bytes)
}

/// A number for a pixel, the same every time.
fn grain(x: u32, y: u32) -> u32 {
    let mixed = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    let mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0xC2B2_AE3D);
    mixed ^ (mixed >> 13)
}

/// `colour` darker, or lighter, by `percent`.
fn shaded(colour: [u8; 3], percent: i32) -> [u8; 3] {
    colour.map(|c| (i32::from(c) * (100 + percent) / 100).clamp(0, 255) as u8)
}

/// The paper's edge round one corner of the sheet, `size` with the map cut
/// out of it: torn a little, darker toward the edge, with a line ruled round
/// the map. PLACEHOLDER art.
fn paper_corner(size: UVec2, right: bool, foot: bool) -> Image {
    let seed = 100 + u32::from(right) * 2 + u32::from(foot);
    picture(size, |x, y| {
        // From the sheet's outer edges, whichever corner this is.
        let x = if right { size.x - 1 - x } else { x };
        let y = if foot { size.y - 1 - y } else { y };
        if x >= BORDER && y >= BORDER {
            return None;
        }
        // The tear wanders a pixel or two every few pixels.
        let torn = |along: u32, side: u32| (grain(along / 3, seed + side) % 3) as i32 / 2;
        let edge = (x as i32 - torn(y, 0)).min(y as i32 - torn(x, 40));
        let speck = (grain(x, y ^ seed) % 7) as i32 - 3;
        match edge {
            i32::MIN..0 => None,
            0 => Some(shaded(PAPER, -55)),
            1 => Some(shaded(PAPER, -18 + speck)),
            _ if x.min(y) == BORDER - 2 => Some(shaded(PAPER, -45)),
            _ => Some(shaded(PAPER, speck)),
        }
    })
}

/// A rounded limb from `a` to `b`, `ra` and `rb` thick at its ends: how far
/// in from its side `at` is, and which way it faces there.
fn limb(at: Vec2, (a, ra): (Vec2, f32), (b, rb): (Vec2, f32)) -> (f32, Vec2) {
    let along = b - a;
    let share = ((at - a).dot(along) / along.length_squared()).clamp(0.0, 1.0);
    let off = at - (a + along * share);
    let radius = ra + (rb - ra) * share;
    (radius - off.length(), off / radius)
}

/// A gloved hand with its thumb over the sheet's edge, and the sleeve going
/// down out of sight. PLACEHOLDER art.
fn hand_picture(right: bool) -> Image {
    const LEATHER: [u8; 3] = [124, 82, 48];
    const CUFF: [u8; 3] = [150, 106, 66];
    const SLEEVE: [u8; 3] = [74, 78, 62];
    let v = Vec2::new;
    // Lowest first: what is drawn, whether the sheet hides it past its edge,
    // and its two ends.
    let limbs = [
        (SLEEVE, true, (v(38.0, 112.0), 19.0), (v(2.0, 200.0), 30.0)),
        (CUFF, true, (v(47.0, 92.0), 20.0), (v(41.0, 106.0), 22.0)),
        (LEATHER, true, (v(56.0, 58.0), 14.0), (v(49.0, 80.0), 17.0)),
        (LEATHER, true, (v(60.0, 46.0), 9.0), (v(58.0, 62.0), 12.0)),
        (LEATHER, false, (v(58.0, 70.0), 11.0), (v(88.0, 50.0), 7.0)),
    ];
    picture(HAND_SIZE, |x, y| {
        let x = if right { HAND_SIZE.x - 1 - x } else { x };
        let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
        let behind = at.x > HAND_ON_SHEET.x - BORDER as f32 && at.y < HAND_ON_SHEET.y + 8.0;
        limbs
            .into_iter()
            .rev()
            .filter(|&(_, hidden, ..)| !(hidden && behind))
            .find_map(|(colour, _, a, b)| {
                let (depth, facing) = limb(at, a, b);
                // Lit from above, in four flat tones.
                let light = facing.dot(Vec2::new(-0.3, -0.95));
                let tone = match light {
                    _ if depth < 1.3 => -62,
                    l if l > 0.55 => 22,
                    l if l > 0.05 => 0,
                    l if l > -0.5 => -20,
                    _ => -38,
                };
                (depth > 0.0).then(|| shaded(colour, tone))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::view3d::CANVAS_3D;

    fn up_and(close: bool) -> HeldMap {
        let mut held = HeldMap::default();
        held.follow(true, close, true, RISE_SECONDS);
        held
    }

    #[test]
    fn it_comes_up_between_the_hands_and_close_to_while_travelling() {
        let mut held = HeldMap::default();
        assert!(!held.shows());
        held.follow(true, false, true, RISE_SECONDS / 2.0);
        assert!(held.shows() && !held.holds(CANVAS_3D.as_vec2() / 2.0, CANVAS_3D));
        held.follow(true, false, true, RISE_SECONDS);
        assert_eq!(held.size(CANVAS_3D), HELD_SIZE);
        assert!(held.holds(Vec2::new(320.0, 180.0), CANVAS_3D));
        assert!(!held.holds(Vec2::new(20.0, 180.0), CANVAS_3D), "a hand");

        held.follow(true, true, true, RISE_SECONDS);
        assert_eq!(held.size(CANVAS_3D), CANVAS_3D.as_vec2());
        assert!(held.holds(Vec2::new(20.0, 180.0), CANVAS_3D));

        // It stays close until there is ground to see, but not for ever.
        held.follow(true, false, false, RISE_SECONDS);
        assert_eq!(held.size(CANVAS_3D), CANVAS_3D.as_vec2());
        held.follow(true, false, false, GROUND_WAIT_SECONDS);
        assert_eq!(held.size(CANVAS_3D), HELD_SIZE);

        held.follow(false, false, true, RISE_SECONDS);
        assert_eq!(
            held,
            HeldMap {
                waited: held.waited,
                ..default()
            }
        );
        assert_eq!(up_and(true).size(CANVAS_3D), CANVAS_3D.as_vec2());
    }

    #[test]
    fn the_player_looks_down_at_it_and_the_view_comes_back_exactly() {
        let rig = CameraRig::default();
        let below = (rig, 60.0);
        assert_eq!(HeldMap::default().over(below, 75.0), below);
        let (seen, fov) = up_and(false).over(below, 75.0);
        assert_eq!(
            (seen.mode, seen.pitch, fov),
            (RigMode::FirstPerson, HELD_PITCH, 75.0)
        );
        assert_eq!(seen.yaw, rig.yaw);
    }

    /// The map's middle stays in the canvas's middle at every size, so a tap
    /// finds the same place in the hands as close to.
    #[test]
    fn the_map_lies_centred_and_nothing_is_drawn_off_the_canvas() {
        let guard = CanvasGuard(2);
        for close in [false, true] {
            let held = up_and(close);
            let laid = lay(SheetPart::Map, &held, CANVAS_3D, guard);
            assert_eq!(laid.at.center(), CANVAS_3D.as_vec2() / 2.0);
            let middle = laid.from + laid.at.size() / 2.0;
            assert_eq!(middle, guard.image_size(CANVAS_3D).as_vec2() / 2.0);
        }
        let held = up_and(true);
        for part in [
            SheetPart::Hand { right: false },
            SheetPart::Hand { right: true },
        ] {
            let left = lay(part, &held, CANVAS_3D, guard).cut(CANVAS_3D);
            let canvas = Rect::from_corners(Vec2::ZERO, CANVAS_3D.as_vec2());
            assert!(left.is_none_or(|laid| canvas.contains(laid.at.min)));
        }
        let away = HeldMap::default();
        let laid = lay(SheetPart::Map, &away, CANVAS_3D, guard);
        assert_eq!(laid.cut(CANVAS_3D), None);
    }
}
