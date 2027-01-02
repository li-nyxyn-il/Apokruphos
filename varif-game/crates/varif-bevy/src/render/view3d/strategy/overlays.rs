//! Switching the strategy view on and off, and building its roads and tokens.

use super::*;

/// Updates [`StrategyView::active`] and [`StrategyView::held`] from
/// [`ActiveBubble`] and `MapOpen` (when [`LevelPlugin`] is present) or `Mode`, `MapOpen`, `PlaybackQueue` and `M` in standalone
/// harnesses.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_strategy_active(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mode: Option<Res<State<Mode>>>,
    world: Option<Res<GameWorld>>,
    queue: Option<Res<PlaybackQueue>>,
    mut map_open: Option<ResMut<MapOpen>>,
    mut strategy: ResMut<StrategyView>,
    bubble: Option<Res<crate::game::level::ActiveBubble>>,
    lapse: Option<Res<crate::render::view3d::time_lapse::TimeLapse>>,
) {
    let mode_val = mode.as_deref().map(|m| *m.get());
    let talking = world
        .as_deref()
        .is_some_and(|w| w.0.conversation.is_some() || w.0.fight.is_some());
    let card_open = queue.as_deref().is_some_and(|q| q.0.card().is_some());
    let busy = queue.as_deref().is_some_and(|q| q.0.busy());

    if let Some(dropped_in) = bubble.map(|b| b.is_dropped_in()) {
        let playing = !matches!(mode_val, Some(Mode::Title | Mode::Editor));
        let up = playing && map_open.as_deref().is_some_and(|open| open.0);
        // Watched in the world, the way needs no map.
        let watched = lapse.is_some_and(|lapse| lapse.is_moving());
        let away =
            playing && !watched && !dropped_in && (mode_val.is_some() || strategy.manual_open);
        // The relief is no sheet of parchment, so it takes the whole screen.
        let relief = dropped_in && up && !strategy.parchment;
        let next = StrategyView {
            active: away || relief,
            held: dropped_in && up && !relief,
            ..*strategy
        };
        strategy.set_if_neq(next);
        return;
    }

    if mode_val.is_some_and(|m| m != Mode::Place) {
        if let Some(open) = map_open.as_mut() {
            open.set_if_neq(MapOpen(false));
        }
    }

    if keys.is_some_and(|k| k.just_pressed(KeyCode::KeyM))
        && !talking
        && !card_open
        && !busy
        && !matches!(mode_val, Some(Mode::Title | Mode::Editor))
    {
        if mode_val == Some(Mode::Place) {
            if let Some(open) = map_open.as_mut() {
                open.0 = !open.0;
            } else {
                strategy.manual_open = !strategy.manual_open;
            }
        } else if mode_val.is_none() {
            strategy.manual_open = !strategy.manual_open;
        }
    }

    let open = map_open.as_deref().is_some_and(|o| o.0);
    let active = strategy_should_be_active(
        mode_val,
        world.as_deref().map(|w| &w.0),
        busy,
        open,
        strategy.manual_open,
    );
    if strategy.active != active {
        strategy.active = active;
    }
}

/// What the strategy overlays are built from: the world, the ground with its
/// origin and material, the map layout, and which world it is.
#[derive(SystemParam)]
pub(crate) struct OverlaySource<'w> {
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    origin: Option<Res<'w, GroundOrigin>>,
    material: Option<Res<'w, TerrainMaterial>>,
    layout: Res<'w, GameLayout>,
    generation: Res<'w, WorldGeneration>,
}

/// What [`build_strategy_overlays`] keeps up to date: the view, the picked
/// place, the coarse terrain's build and what the overlays were built for.
#[derive(SystemParam)]
pub(crate) struct OverlayState<'w> {
    strategy: ResMut<'w, StrategyView>,
    selected: ResMut<'w, SelectedPlace>,
    terrain_state: ResMut<'w, StrategyTerrainState>,
    overlay_state: ResMut<'w, StrategyOverlayState>,
}

/// The overlay entities already spawned: road ribbons, place tokens and the
/// party token.
#[derive(SystemParam)]
pub(crate) struct OldOverlays<'w, 's> {
    roads: Query<'w, 's, Entity, With<StrategyRoadMesh>>,
    places: Query<'w, 's, Entity, With<StrategyPlaceToken>>,
    party: Query<'w, 's, Entity, With<StrategyPartyToken>>,
}

/// Builds or updates `StrategySpots`, the coarse `StrategyTerrain` background
/// task, 3D road ribbons, place tokens and party token whenever the world
/// generation, layout or zoom changes.
pub(crate) fn build_strategy_overlays(
    mut commands: Commands,
    source: OverlaySource,
    state: OverlayState,
    token_meshes: Option<Res<StrategyTokenMeshes>>,
    mut meshes: ResMut<Assets<Mesh>>,
    old: OldOverlays,
) {
    let OverlaySource {
        game,
        ground,
        origin,
        material,
        layout,
        generation,
    } = source;
    let OverlayState {
        mut strategy,
        mut selected,
        mut terrain_state,
        mut overlay_state,
    } = state;
    let Some(game) = game else {
        return;
    };
    let world = &game.0;
    let current_gen = generation.0;
    let new_world = overlay_state.built_generation != Some(current_gen);

    // Update StrategySpots on new world or live layout edit (even before
    // terrain meshes are ready, so picking and layout hot-reload always work).
    let spots_changed = new_world || layout.is_changed();
    let spots = strategy_spots(&layout, world);
    if spots_changed {
        if new_world {
            let roads = ground.as_deref().map(|g| &g.gen.roads);
            strategy.centre = clamp_map(party_map_point(world, &spots, roads));
            selected.set_if_neq(SelectedPlace(None));
        }
        commands.insert_resource(spots.clone());
    }

    let (ground, origin, material) = (ground.as_deref(), origin.as_deref(), material.as_deref());
    poll_strategy_terrain(
        &mut commands,
        &mut terrain_state,
        current_gen,
        (ground, origin, material),
        overlay_visibility(&strategy),
        &mut meshes,
    );
    // Start background strategy terrain build only once the relief is looked at.
    if strategy.active
        && !strategy.parchment
        && terrain_state.built_for != Some(current_gen)
        && terrain_state.building.is_none()
    {
        if let Some(ground) = ground {
            let gen = ground.gen.clone();
            let colours = ground.colours.clone();
            let task = AsyncComputeTaskPool::get()
                .spawn(async move { mesh_strategy_terrain(&gen, &colours) });
            terrain_state.building = Some((current_gen, task));
        }
    }

    let (Some(ground), Some(origin), Some(material)) = (ground, origin, material) else {
        return;
    };
    let tokens = match token_meshes {
        Some(existing) => existing.clone(),
        None => {
            let created = token_meshes_for(ground, &mut meshes);
            commands.insert_resource(created.clone());
            created
        }
    };
    let vis = overlay_visibility(&strategy);
    let drawn = Drawn {
        ground,
        origin: *origin,
        material,
        vis,
    };

    // Rebuild road ribbon mesh on new world, layout change, or zoom tier change.
    if spots_changed || overlay_state.road_zoom != Some(strategy.zoom) {
        for entity in &old.roads {
            commands.entity(entity).despawn();
        }
        spawn_road_ribbon(
            &mut commands,
            &mut meshes,
            &drawn,
            world,
            &spots,
            strategy.zoom,
        );
        overlay_state.road_zoom = Some(strategy.zoom);
    }

    // Rebuild place & party 3D tokens on new world or layout change.
    if spots_changed || old.places.is_empty() {
        for entity in old.places.iter().chain(&old.party) {
            commands.entity(entity).despawn();
        }
        let scale_xz = strategy.zoom.metres_per_pixel();
        spawn_tokens(
            &mut commands,
            &drawn,
            &tokens,
            world,
            &spots,
            selected.0,
            Vec3::new(scale_xz, TOKEN_HEIGHT_METRES, scale_xz),
        );
        overlay_state.built_generation = Some(current_gen);
    }
}

/// Where each place sits on the strategy map, by the layout.
pub(super) fn strategy_spots(layout: &GameLayout, world: &VarifWorld) -> StrategySpots {
    StrategySpots(
        layout
            .0
            .positions(world)
            .into_iter()
            .map(|(x, y)| Vec2::new(x, y))
            .collect(),
    )
}

/// Shown while the 3D strategy map is up, hidden behind the parchment.
pub(super) fn overlay_visibility(strategy: &StrategyView) -> Visibility {
    if strategy.active && !strategy.parchment {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

/// Swaps in the coarse strategy terrain once its background build is done,
/// if it was built for `current_gen` and the ground is ready.
pub(super) fn poll_strategy_terrain(
    commands: &mut Commands,
    terrain_state: &mut StrategyTerrainState,
    current_gen: u32,
    (ground, origin, material): (
        Option<&Ground>,
        Option<&GroundOrigin>,
        Option<&TerrainMaterial>,
    ),
    vis: Visibility,
    meshes: &mut Assets<Mesh>,
) {
    let Some((gen_id, mut task)) = terrain_state.building.take() else {
        return;
    };
    let Some(mesh) = check_ready(&mut task) else {
        terrain_state.building = Some((gen_id, task));
        return;
    };
    if gen_id != current_gen {
        return;
    }
    let (Some(ground), Some(origin), Some(material)) = (ground, origin, material) else {
        return;
    };
    if let Some(old) = terrain_state.entity.take() {
        commands.entity(old).despawn();
    }
    let entity = commands
        .spawn((
            Mesh3d(meshes.add(to_bevy_mesh(&mesh, &ground.palette))),
            MeshMaterial3d(material.0.clone()),
            Transform::from_translation(map_to_world_pos(MAP_CENTRE, 0.0, *origin)),
            vis,
            StrategyTerrain,
        ))
        .id();
    terrain_state.entity = Some(entity);
    terrain_state.built_for = Some(gen_id);
}

/// The shared 3D token meshes, painted from the ground's palette.
pub(super) fn token_meshes_for(ground: &Ground, meshes: &mut Assets<Mesh>) -> StrategyTokenMeshes {
    let palette = &ground.palette;
    let token = |swatch: &str, radius: f32, height: f32| {
        build_token_mesh(palette, palette.swatch(swatch), radius, height)
    };
    StrategyTokenMeshes {
        place_normal: meshes.add(token("Sun Stone", PLACE_TOKEN_RADIUS_PX, 1.0)),
        place_selected: meshes.add(token("Star Gold", PLACE_TOKEN_RADIUS_PX * 1.25, 1.2)),
        camp: meshes.add(token("Sunset Orange", CAMP_TOKEN_RADIUS_PX, 1.3)),
        mark: meshes.add(token("Dried Blood", PLACE_TOKEN_RADIUS_PX, 1.0)),
        party: meshes.add(token("Cloak Bright", PARTY_TOKEN_RADIUS_PX, 1.5)),
    }
}

/// What the overlays are drawn on and with, and whether they show.
pub(super) struct Drawn<'a> {
    ground: &'a Ground,
    origin: GroundOrigin,
    material: &'a TerrainMaterial,
    vis: Visibility,
}

/// The rivers the height map makes that the strategic view draws: those this
/// many cells wide, 190 m. ASSUMPTION.
const GREAT_RIVER: i32 = 96;

/// Spawns the road and river ribbons, as wide on screen at every `zoom`.
pub(super) fn spawn_road_ribbon(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    drawn: &Drawn,
    world: &VarifWorld,
    spots: &StrategySpots,
    zoom: StrategyZoom,
) {
    let ground = drawn.ground;
    let polylines = road_polylines(world, spots, Some(&ground.gen.roads));
    let ribbon = build_road_ribbon_mesh(
        &polylines,
        STRATEGY_ROAD_WIDTH_PX * zoom.metres_per_pixel(),
        ground.colours.road,
        ground.palette.swatch("Canyon Shade"),
    );
    commands.spawn((
        Mesh3d(meshes.add(to_bevy_mesh(&ribbon, &ground.palette))),
        MeshMaterial3d(drawn.material.0.clone()),
        Transform::from_translation(map_to_world_pos(MAP_CENTRE, STRATEGY_ROAD_Y, drawn.origin)),
        drawn.vis,
        StrategyRoadMesh,
    ));
    let great = ground
        .gen
        .maps
        .streams
        .rivers(GREAT_RIVER, &ground.gen.maps);
    let great = great
        .into_iter()
        .map(|line| line.into_iter().map(world_cell_to_map).collect());
    let rivers: Vec<(bool, Vec<Vec2>)> = water_polylines(&ground.gen)
        .into_iter()
        .chain(great)
        .map(|line| (true, line))
        .collect();
    if rivers.is_empty() {
        return;
    }
    let water = ground.colours.water;
    let width = STRATEGY_ROAD_WIDTH_PX * zoom.metres_per_pixel();
    let ribbon = build_road_ribbon_mesh(&rivers, width, water, water);
    // Under the roads, which cross them.
    let at = map_to_world_pos(MAP_CENTRE, STRATEGY_ROAD_Y - 100.0, drawn.origin);
    commands.spawn((
        Mesh3d(meshes.add(to_bevy_mesh(&ribbon, &ground.palette))),
        MeshMaterial3d(drawn.material.0.clone()),
        Transform::from_translation(at),
        drawn.vis,
        StrategyRoadMesh,
    ));
}

/// Spawns a token on each place, the `selected` one larger, and the party's.
pub(super) fn spawn_tokens(
    commands: &mut Commands,
    drawn: &Drawn,
    tokens: &StrategyTokenMeshes,
    world: &VarifWorld,
    spots: &StrategySpots,
    selected: Option<PlaceId>,
    token_scale: Vec3,
) {
    let material = &drawn.material.0;
    for (index, &spot) in spots.0.iter().enumerate() {
        let place_id = PlaceId(index as u32);
        let mesh_handle = if selected == Some(place_id) {
            tokens.place_selected.clone()
        } else {
            tokens.place_normal.clone()
        };
        commands.spawn((
            Mesh3d(mesh_handle),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(map_to_world_pos(spot, STRATEGY_PLACE_Y, drawn.origin))
                .with_scale(token_scale),
            SurfaceObjectId(SURFACE_ID_STRATEGY_PLACE_BASE.saturating_add(index as u16)),
            drawn.vis,
            StrategyPlaceToken(place_id),
        ));
    }
    let party_spot = party_map_point(world, spots, Some(&drawn.ground.gen.roads));
    commands.spawn((
        Mesh3d(tokens.party.clone()),
        MeshMaterial3d(material.clone()),
        Transform::from_translation(map_to_world_pos(party_spot, STRATEGY_PARTY_Y, drawn.origin))
            .with_scale(token_scale),
        SurfaceObjectId(SURFACE_ID_STRATEGY_PARTY),
        drawn.vis,
        StrategyPartyToken,
    ));
}
