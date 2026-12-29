//! The strategy HUD: spawning it, and keeping it and the parchment in step.

use super::*;

/// Spawns the top-left HUD and top-right parchment toggle button once the
/// title screen is left (or immediately when running without `State<Mode>`).
pub(crate) fn spawn_strategy_hud(
    mut commands: Commands,
    game: Option<Res<GameWorld>>,
    mode: Option<Res<State<Mode>>>,
    strategy: Res<StrategyView>,
    mut state: ResMut<StrategyOverlayState>,
    mut gestures: Option<ResMut<Messages<PointerGesture>>>,
) {
    if mode.as_deref().is_some_and(|m| *m.get() == Mode::Title) {
        return;
    }
    if !state.cleared_title_gestures {
        if let Some(gestures) = gestures.as_mut() {
            gestures.clear();
        }
        state.cleared_title_gestures = true;
    }
    if state.hud_spawned {
        return;
    }
    let Some(game) = game else {
        return;
    };
    let initial = strategy_hud_text(
        &game.0,
        &Shown::of(&game.0),
        PickedWords::default(),
        None,
        &strategy,
        Doing::Walking,
    );
    commands.spawn((
        Text::new(initial),
        TextFont::from_font_size(16.0),
        TextColor(INK),
        BackgroundColor(PANEL),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0),
            top: Val::Px(8.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
        StrategyHud,
        BlocksTaps,
    ));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(8.0),
            top: Val::Px(8.0),
            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
            display: if strategy.open() {
                Display::Flex
            } else {
                Display::None
            },
            ..default()
        },
        BackgroundColor(BUTTON),
        ParchmentToggleButton,
        BlocksTaps,
        children![(
            Text::new("Parchment"),
            TextFont::from_font_size(16.0),
            TextColor(INK),
            ParchmentToggleLabel,
        )],
    ));
    state.hud_spawned = true;
}

/// What the parchment and the strategy HUD show: the world, the ground, the
/// spots, the picked place, the playback and the HUD's note.
#[derive(SystemParam)]
pub(crate) struct ParchmentHudState<'w> {
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    spots: Option<Res<'w, StrategySpots>>,
    selected: Res<'w, SelectedPlace>,
    pin: Res<'w, crate::game::marks::SelectedPin>,
    sighting: Option<Res<'w, crate::game::travel::Sighting>>,
    lapse: Option<Res<'w, crate::render::view3d::time_lapse::TimeLapse>>,
    trip: Option<Res<'w, CampTrip>>,
    queue: Option<Res<'w, PlaybackQueue>>,
    note: Option<Res<'w, HudNote>>,
    gaze: Option<Res<'w, crate::render::view3d::stargaze::Stargaze>>,
    route: Res<'w, MapRoute>,
}

/// Which entities `parchment_pieces` reads.
pub(super) type ParchmentPiecesFilter = (With<ParchmentMapPiece>, Without<ParchmentOverviewPiece>);

/// Which entities `parchment_overview` reads.
pub(super) type ParchmentOverviewFilter =
    (With<ParchmentOverviewPiece>, Without<ParchmentMapPiece>);

/// Which entities `parchment_marks` reads.
pub(super) type ParchmentMarksFilter = (
    With<ParchmentKeepsSize>,
    Without<ParchmentKeepsWidth>,
    Without<ParchmentPartyMarker>,
);

/// Which entities `parchment_lines` reads.
pub(super) type ParchmentLinesFilter = (
    With<ParchmentKeepsWidth>,
    Without<ParchmentKeepsSize>,
    Without<ParchmentPartyMarker>,
);

/// Which entities `parchment_party` reads.
pub(super) type ParchmentPartyFilter = (With<ParchmentPartyMarker>, Without<ParchmentKeepsWidth>);

/// The parchment's pieces and marks.
#[derive(SystemParam)]
pub(crate) struct ParchmentNodes<'w, 's> {
    parchment_pieces: Query<'w, 's, &'static mut Visibility, ParchmentPiecesFilter>,
    parchment_overview: Query<'w, 's, &'static mut Visibility, ParchmentOverviewFilter>,
    parchment_dots: Query<'w, 's, (&'static ParchmentPlaceDot, &'static mut Sprite)>,
    parchment_marks: Query<'w, 's, &'static mut Transform, ParchmentMarksFilter>,
    parchment_lines: Query<'w, 's, &'static mut Transform, ParchmentLinesFilter>,
    parchment_party: Query<'w, 's, &'static mut Transform, ParchmentPartyFilter>,
}

/// The strategy HUD's text and the parchment toggle.
#[derive(SystemParam)]
pub(crate) struct StrategyHudNodes<'w, 's> {
    huds: Query<'w, 's, &'static mut Text, (With<StrategyHud>, Without<ParchmentToggleLabel>)>,
    toggle_nodes: Query<'w, 's, &'static mut Node, With<ParchmentToggleButton>>,
    toggle_labels:
        Query<'w, 's, &'static mut Text, (With<ParchmentToggleLabel>, Without<StrategyHud>)>,
}

/// Updates parchment tile/overview visibility, parchment mark scales/colours,
/// party marker on parchment, and the top-left HUD + parchment toggle button.
pub(crate) fn update_strategy_parchment_and_hud(
    strategy: Res<StrategyView>,
    parchment_hud_state: ParchmentHudState,
    parchment_nodes: ParchmentNodes,
    strategy_hud_nodes: StrategyHudNodes,
) {
    let StrategyHudNodes {
        mut huds,
        mut toggle_nodes,
        mut toggle_labels,
    } = strategy_hud_nodes;
    let ParchmentNodes {
        mut parchment_pieces,
        mut parchment_overview,
        mut parchment_dots,
        mut parchment_marks,
        mut parchment_lines,
        mut parchment_party,
    } = parchment_nodes;
    let ParchmentHudState {
        game,
        ground,
        spots,
        selected,
        pin,
        sighting,
        lapse,
        trip,
        queue,
        note,
        gaze,
        route,
    } = parchment_hud_state;
    let roads = ground.as_deref().map(|g| &g.gen.roads);

    let (full_vis, overview_vis) = match strategy.zoom {
        StrategyZoom::Close | StrategyZoom::Regional => (Visibility::Visible, Visibility::Hidden),
        StrategyZoom::Overview => (Visibility::Hidden, Visibility::Visible),
    };
    for mut vis in &mut parchment_pieces {
        vis.set_if_neq(full_vis);
    }
    for mut vis in &mut parchment_overview {
        vis.set_if_neq(overview_vis);
    }
    let p_scale = strategy.zoom.map_scale();
    for mut tf in &mut parchment_marks {
        let wanted = Vec3::new(p_scale, p_scale, 1.0);
        if tf.scale != wanted {
            tf.scale = wanted;
        }
    }
    for mut tf in &mut parchment_lines {
        let wanted = Vec3::new(1.0, p_scale, 1.0);
        if tf.scale != wanted {
            tf.scale = wanted;
        }
    }
    for (dot, mut sprite) in &mut parchment_dots {
        let wanted = if selected.0 == Some(dot.0) {
            Color::srgb(1.0, 0.82, 0.2)
        } else {
            Color::srgb(0.93, 0.87, 0.7)
        };
        if sprite.color != wanted {
            sprite.color = wanted;
        }
    }
    if let (Some(game), Some(spots)) = (game.as_deref(), spots.as_deref()) {
        let party_map = match queue.as_deref() {
            Some(queue) => spot_map_point(queue.0.shown.spot, &game.0, spots, roads),
            None => party_map_point(&game.0, spots, roads),
        };
        let party_2d = map_to_world(party_map);
        let wanted_party_scale = Vec3::new(p_scale, p_scale, 1.0);
        for mut tf in &mut parchment_party {
            if tf.translation.truncate() != party_2d {
                tf.translation = party_2d.extend(tf.translation.z);
            }
            if tf.scale != wanted_party_scale {
                tf.scale = wanted_party_scale;
            }
        }
    }

    let toggle_display = if strategy.open() {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut toggle_nodes {
        if node.display != toggle_display {
            node.display = toggle_display;
        }
    }
    let label = if strategy.parchment {
        "3D map"
    } else {
        "Parchment"
    };
    for mut text in &mut toggle_labels {
        if text.0 != label {
            text.0 = label.to_string();
        }
    }

    if let Some(game) = game.as_deref() {
        let shown = queue
            .as_deref()
            .map_or_else(|| Shown::of(&game.0), |q| q.0.shown);
        let note_str = note.as_deref().and_then(|n| n.0.as_deref());
        let way = (route.way.as_ref()).map(|way| way.words(game.0.travel_mode));
        let text = strategy_hud_text(
            &game.0,
            &shown,
            PickedWords {
                place: selected.0,
                pin: pin.name(&game.0),
                to_camp: trip.is_some_and(|trip| trip.bound),
                way,
            },
            note_str,
            &strategy,
            if lapse.is_some_and(|lapse| lapse.is_moving()) {
                Doing::Watching
            } else if sighting.is_some_and(|sighting| sighting.0) {
                Doing::Sighting
            } else if gaze.is_some_and(|gaze| gaze.is_open()) {
                Doing::Gazing
            } else {
                Doing::Walking
            },
        );
        for mut hud in &mut huds {
            if hud.0 != text {
                hud.0 = text.clone();
            }
        }
    }
}
