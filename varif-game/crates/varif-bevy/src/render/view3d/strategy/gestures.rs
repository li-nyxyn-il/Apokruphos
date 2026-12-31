//! Taps, drags and zooms on the strategy map.

use super::*;
use crate::game::marks::SelectedPin;

/// Where a tap lands on the strategy map: the window, the canvas, and the
/// buttons and panels that keep it off the map.
#[derive(SystemParam)]
pub(crate) struct StrategyTapScreen<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    fit: Res<'w, CanvasFit>,
    canvas: Res<'w, CanvasSize>,
    held: Res<'w, HeldMap>,
    toggle_buttons: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
        ),
        With<ParchmentToggleButton>,
    >,
    panels: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
        ),
        With<BlocksTaps>,
    >,
}

/// The places' spots, the world and the playback, which decide what a tap
/// may do.
#[derive(SystemParam)]
pub(crate) struct StrategyMapState<'w> {
    spots: Option<Res<'w, StrategySpots>>,
    game: Option<Res<'w, GameWorld>>,
    queue: Option<Res<'w, PlaybackQueue>>,
    ground: Option<Res<'w, Ground>>,
    trip: Option<ResMut<'w, CampTrip>>,
}

/// Handles panning, 3-tier zooming, place picking, and the parchment toggle
/// while the map is up, held or over the whole screen.
pub(crate) fn use_strategy_gestures(
    mut gestures: MessageReader<PointerGesture>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Res<Time>,
    strategy_tap_screen: StrategyTapScreen,
    strategy_map_state: StrategyMapState,
    mut strategy: ResMut<StrategyView>,
    (mut selected, mut pin): (ResMut<SelectedPlace>, ResMut<SelectedPin>),
) {
    let StrategyMapState {
        spots,
        game,
        queue,
        ground,
        mut trip,
    } = strategy_map_state;
    let StrategyTapScreen {
        windows,
        fit,
        canvas,
        held,
        toggle_buttons,
        panels,
    } = strategy_tap_screen;
    let card_open = queue.as_deref().is_some_and(|q| q.0.card().is_some());
    let talking = game
        .as_deref()
        .is_some_and(|w| w.0.conversation.is_some() || w.0.fight.is_some());
    let Some(window) = windows
        .single()
        .ok()
        .filter(|_| strategy.open() && !card_open && !talking)
    else {
        gestures.clear();
        return;
    };

    // Keyboard controls while in strategy view: P for parchment, +/- for zoom,
    // WASD / arrows to pan across the Neck.
    if let Some(keys) = keys.as_deref() {
        if keys.just_pressed(KeyCode::KeyP) {
            strategy.parchment = !strategy.parchment;
        }
        if keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
            let next = strategy.zoom.closer();
            if next != strategy.zoom {
                strategy.zoom = next;
            }
        }
        if keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
            let next = strategy.zoom.further();
            if next != strategy.zoom {
                strategy.zoom = next;
            }
        }
        let dx = i8::from(keys.any_pressed([KeyCode::KeyD, KeyCode::ArrowRight]))
            - i8::from(keys.any_pressed([KeyCode::KeyA, KeyCode::ArrowLeft]));
        let dy = i8::from(keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowDown]))
            - i8::from(keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowUp]));
        if dx != 0 || dy != 0 {
            let delta = Vec2::new(f32::from(dx), f32::from(dy)).normalize()
                * KEY_PAN_CANVAS_PX_PER_SEC
                * strategy.zoom.map_scale()
                * time.delta_secs();
            strategy.centre = clamp_map(strategy.centre + delta);
        }
    }

    let to_canvas = window.scale_factor() / fit.scale as f32;
    for gesture in gestures.read() {
        if let PointerGesture::Tap { at } = gesture {
            let phys = *at * window.scale_factor();
            let hit_parchment = toggle_buttons
                .iter()
                .any(|(node, tf, vis)| vis.get() && node.contains_point(*tf, phys));
            if hit_parchment {
                strategy.parchment = !strategy.parchment;
                continue;
            }
            if on_panel(&panels, phys) {
                continue;
            }
        }
        let scale = strategy.zoom.map_scale();
        let map_at = |at: Vec2| {
            fit.window_to_canvas(at * window.scale_factor(), canvas.0)
                // Past the sheet's edge is the world, or a hand.
                .filter(|&on_canvas| !strategy.parchment || held.holds(on_canvas, canvas.0))
                .map(|on_canvas| {
                    canvas_to_map(on_canvas, canvas.0, snapped_map_centre(&strategy), scale)
                })
        };
        match *gesture {
            PointerGesture::Tap { at } => {
                if let (Some(spots), Some(point)) = (spots.as_deref(), map_at(at)) {
                    let radius = HIT_RADIUS * to_canvas * scale;
                    let roads = ground.as_deref().map(|g| &g.gen.roads);
                    let camp = game
                        .as_deref()
                        .and_then(|game| camp_map_point(&game.0, spots, roads))
                        .map(|at| at.distance(point))
                        .filter(|&far| far <= radius);
                    let hit = nearest_within(&spots.0, point, radius).filter(|&place| {
                        camp.is_none_or(|far| spots.0[place].distance(point) <= far)
                    });
                    if let Some(trip) = trip.as_mut() {
                        if hit.is_none() && camp.is_some() {
                            trip.go_to_camp();
                        } else if hit.is_none() && trip.bound {
                            trip.go_elsewhere();
                        }
                    }
                    selected.set_if_neq(SelectedPlace(hit.map(|index| PlaceId(index as u32))));
                    let gen = ground.as_deref().map(|g| &*g.gen);
                    let picked = (game.as_deref())
                        .filter(|_| hit.is_none() && camp.is_none())
                        .and_then(|game| pin_at(&game.0, spots, gen, &pin, (point, radius)));
                    pin.set_if_neq(SelectedPin(picked));
                }
            }
            PointerGesture::RightTap { .. } => {}
            PointerGesture::Drag { by } => {
                // The map follows the finger, so the camera centre moves the opposite way.
                let moved = -by * to_canvas * scale;
                strategy.centre = clamp_map(strategy.centre + moved);
            }
            PointerGesture::Zoom { closer, at } => {
                let next = if closer {
                    strategy.zoom.closer()
                } else {
                    strategy.zoom.further()
                };
                if next != strategy.zoom {
                    let fixed = map_at(at).unwrap_or(strategy.centre);
                    strategy.centre =
                        clamp_map(zoom_about(strategy.centre, fixed, scale, next.map_scale()));
                    strategy.zoom = next;
                }
            }
        }
    }
}
