//! Telling the player's people what to do while a fight in real time is
//! paused ([`crate::game::skirmish`]).
//!
//! A click on someone takes the camera to them, and chooses one of the
//! player's people, or all of them by the player themselves. A right click on
//! a foe sends the chosen at them, and one on the ground sends them there
//! ([`point_while_paused`]). A ring lies under each who is chosen, a mark
//! where each who holds ground is to stand, and a red ring under each foe
//! someone was sent at ([`draw_the_orders`]). Paused or not, a gold ring lies
//! round each who has a ward, and round each spirit held by its name.
//!
//! PLACEHOLDER shapes, as in [`super::skirmish`].

use bevy::prelude::*;
use varif_core::combat::live::{Spot, Style, Tell};
use varif_core::combat::{ActorKey, Side};
use varif_core::Material;

use super::ground::GroundOrigin;
use super::params::{CanvasLayout, GroundView};
use super::rig::{feet_height, feet_position};
use super::skirmish::{over, FreeCamera, LOOKS_AT};
use super::surface::SurfaceObjectId;
use super::tactical::{
    canvas_point, canvas_ray, chunk_height, painted_as, pick_cell, FighterShape, TapScreen,
};
use super::townsfolk::SURFACE_ID_MARK;
use crate::game::skirmish::{cells_of, is_live, Skirmish};
use crate::game::GameWorld;
use crate::input::PointerGesture;
use crate::render::camera::{CanvasSubPixel, WorldCamera, PERSPECTIVE_FOV_DEGREES};
use crate::render::hud::on_panel;

/// How near a click must come to someone to mean them, in logical pixels.
const CLICK_REACH: f32 = 40.0;

/// A ring on the ground: how far across its middle is from its rim, and how
/// thick it is, in metres.
const RING: (f32, f32) = (0.75, 0.06);

/// Reads the clicks in a paused fight: see the module.
#[allow(clippy::too_many_arguments)]
pub(crate) fn point_while_paused(
    mut gestures: MessageReader<PointerGesture>,
    game: Option<Res<GameWorld>>,
    skirmish: Option<ResMut<Skirmish>>,
    screen: TapScreen,
    canvas: (CanvasLayout, Res<CanvasSubPixel>),
    cameras: Query<&Transform, With<WorldCamera>>,
    ground: GroundView,
    shapes: Query<(&FighterShape, &Transform), Without<WorldCamera>>,
    mut was: Local<Option<ActorKey>>,
    mut free: ResMut<FreeCamera>,
) {
    let game = game.filter(|game| is_live(&game.0));
    let active = game.as_ref().and_then(|game| game.0.fight.as_ref());
    let live = active.and_then(|active| Some((active, active.live.as_ref()?)));
    let paused = skirmish.filter(|skirmish| skirmish.paused);
    let (Ok(window), Ok(camera), Some((active, live)), Some(mut skirmish)) =
        (screen.windows.single(), cameras.single(), live, paused)
    else {
        gestures.clear();
        return;
    };
    // The camera goes to whoever is chosen, however that was done.
    if *was != skirmish.chosen {
        *was = skirmish.chosen;
        if free.share > 0.0 {
            free.follows = skirmish.chosen.or(live.player);
        }
    }
    let scale = window.scale_factor();
    let (layout, slide) = &canvas;
    let shown = |shape: &Transform| {
        let middle = shape.translation + Vec3::Y * LOOKS_AT;
        (camera.forward().dot(middle - camera.translation) > 0.0).then(|| {
            let fov = PERSPECTIVE_FOV_DEGREES;
            let on_canvas = canvas_point(middle, layout.size.0, slide.0, fov, camera);
            (on_canvas * layout.fit.scale as f32 + layout.fit.offset.as_vec2()) / scale
        })
    };
    let nearest = |at: Vec2, only: &dyn Fn(ActorKey) -> bool| {
        shapes
            .iter()
            .filter(|(shape, _)| only(shape.0))
            .filter_map(|(shape, there)| Some((shown(there)?.distance(at), shape.0)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|(far, _)| *far <= CLICK_REACH)
            .map(|(_, key)| key)
    };
    for gesture in gestures.read() {
        let (at, right) = match gesture {
            PointerGesture::Tap { at } => (*at, false),
            PointerGesture::RightTap { at } => (*at, true),
            _ => continue,
        };
        if free.share < 1.0 || on_panel(&screen.panels, at * scale) {
            continue;
        }
        if !right {
            let Some(key) = nearest(at, &|_| true) else {
                continue;
            };
            free.follows = Some(key);
            if live.player == Some(key) {
                skirmish.chosen = None;
            } else if live.takes_orders(&active.fight, key) {
                skirmish.chosen = Some(key);
            }
            *was = skirmish.chosen;
            continue;
        }
        let foe = nearest(at, &|key| {
            let fighter = active.fight.fighter(key);
            fighter.is_some_and(|f| f.is_up() && f.side != Side::PARTY)
        });
        if let Some(foe) = foe {
            skirmish.tell(Tell::Strike(foe));
            continue;
        }
        let there = ground.origin.as_deref().zip(ground.stream.as_deref());
        let there = there.and_then(|(origin, stream)| {
            let on_canvas = layout.fit.window_to_canvas(at * scale, layout.size.0)?;
            let fov = PERSPECTIVE_FOV_DEGREES;
            let ray = canvas_ray(on_canvas, layout.size.0, slide.0, fov, camera);
            pick_cell(ray, *origin, |cell| chunk_height(stream, cell))
        });
        if let Some(cell) = there {
            skirmish.tell(Tell::Go(Spot::middle(cell)));
        }
    }
}

/// A ring or a mark on the ground.
#[derive(Component)]
pub struct OrderShape;

/// The shapes that lie on the ground, once made: under those chosen, where
/// they are to stand, under those they were sent at, and round the warded and
/// the held.
type Lying = [Handle<Mesh>; 4];

/// Lays out the rings and marks.
pub(crate) fn draw_the_orders(
    mut commands: Commands,
    view: GroundView,
    (game, skirmish): (Option<Res<GameWorld>>, Option<Res<Skirmish>>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut made: Local<Option<Lying>>,
    laid: Query<Entity, With<OrderShape>>,
) {
    for shape in &laid {
        commands.entity(shape).despawn();
    }
    let game = game.filter(|game| is_live(&game.0));
    let active = game.as_ref().and_then(|game| game.0.fight.as_ref());
    let live = active.and_then(|active| Some((active, active.live.as_ref()?)));
    let (Some((active, live)), Some(skirmish)) = (live, skirmish) else {
        return;
    };
    let (Some(ground), Some(material), Some(origin), Some(stream)) = (
        view.ground.as_deref(),
        view.material.as_deref(),
        view.origin.as_deref(),
        view.stream.as_deref(),
    ) else {
        return;
    };
    let [chosen, stands, sent, warded] = made.get_or_insert_with(|| {
        let palette = &ground.palette;
        let mut lying = |mesh: Mesh, swatch: &str| {
            let swatch = palette.swatch(swatch);
            meshes.add(painted_as(mesh, palette, swatch, Material::Steel))
        };
        let ring = |out: f32| {
            let across = RING.0 + out;
            Torus::new(across - RING.1, across + RING.1).mesh().build()
        };
        let mark = Cuboid::new(0.7, 2.0 * RING.1, 0.7).mesh().build();
        let mark = mark.rotated_by(Quat::from_rotation_y(std::f32::consts::FRAC_PI_4));
        [
            lying(ring(0.0), "Zenith Blue"),
            lying(mark, "Zenith Blue"),
            lying(ring(0.0), "Signal Red"),
            lying(ring(0.2), "Star Gold"),
        ]
    });
    let told = skirmish.told(active);
    let mut lie = |mesh: &Handle<Mesh>, at: bevy::math::DVec2| {
        let place = over(at);
        let Some(height) = feet_height(stream, &place) else {
            return;
        };
        let origin: GroundOrigin = *origin;
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.0.clone()),
            Transform::from_translation(feet_position(&place, height + RING.1, origin)),
            SurfaceObjectId(SURFACE_ID_MARK),
            OrderShape,
            Name::new("Order"),
        ));
    };
    for (&key, body) in &live.bodies {
        let fighter = active.fight.fighter(key).filter(|f| f.is_up());
        if fighter.is_some_and(|f| f.ward > 0 || f.bound.is_some()) {
            lie(warded, skirmish.place(key, body.at));
        }
    }
    if !skirmish.paused {
        return;
    }
    let mut struck: Vec<ActorKey> = Vec::new();
    for (&key, body) in &live.bodies {
        if !live.takes_orders(&active.fight, key) {
            continue;
        }
        if told.contains(&key) {
            lie(chosen, skirmish.place(key, body.at));
        }
        match body.orders.strike {
            Some(foe) if !struck.contains(&foe) => struck.push(foe),
            None if body.orders.style == Style::Hold => lie(stands, cells_of(body.home)),
            _ => {}
        }
    }
    for foe in struck {
        if let Some(body) = live.bodies.get(&foe) {
            lie(sent, skirmish.place(foe, body.at));
        }
    }
}
