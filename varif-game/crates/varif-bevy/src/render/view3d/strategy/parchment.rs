//! The painted parchment map layer.

use super::*;

/// What the parchment layer is drawn from: the view, the world, the ground,
/// the spots and layout, which world it is, and the canvas it draws to.
#[derive(SystemParam)]
pub(crate) struct ParchmentSource<'w> {
    strategy: Res<'w, StrategyView>,
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    spots: Option<Res<'w, StrategySpots>>,
    layout: Res<'w, GameLayout>,
    generation: Res<'w, WorldGeneration>,
    canvas: Res<'w, PixelCanvas>,
}

/// The parchment's marks already spawned.
#[derive(SystemParam)]
pub(crate) struct OldParchmentMarks<'w, 's> {
    old_roads: Query<'w, 's, Entity, With<ParchmentRoadLine>>,
    old_dots: Query<'w, 's, Entity, With<ParchmentPlaceDot>>,
    old_party: Query<'w, 's, Entity, With<ParchmentPartyMarker>>,
}

/// Lazily spawns the painted parchment map (`strategic.rs`) pieces, camera and
/// marks on [`PARCHMENT_LAYER`] the first time `StrategyView.parchment` is on,
/// and rebuilds its marks when the world or layout changes.
pub(crate) fn sync_parchment_layer(
    mut commands: Commands,
    parchment_source: ParchmentSource,
    mut images: ResMut<Assets<Image>>,
    mut state: ResMut<StrategyOverlayState>,
    old_parchment_marks: OldParchmentMarks,
) {
    let OldParchmentMarks {
        old_roads,
        old_dots,
        old_party,
    } = old_parchment_marks;
    let ParchmentSource {
        strategy,
        game,
        ground,
        spots,
        layout,
        generation,
        canvas,
    } = parchment_source;
    if !strategy.parchment && !state.parchment_spawned {
        return;
    }
    if !state.parchment_spawned {
        commands.spawn((
            Camera2d,
            Camera {
                order: -2,
                is_active: false,
                clear_color: ClearColorConfig::Custom(Color::srgb(0.02, 0.02, 0.06)),
                ..default()
            },
            RenderTarget::from(canvas.0.clone()),
            Msaa::Off,
            RenderLayers::layer(PARCHMENT_LAYER),
            ParchmentCamera,
        ));
        match decode_picture(MAP_PICTURE) {
            Ok(picture) => {
                for piece in cut_into_pieces(&picture, PIECE_SIDE) {
                    let centre = rect_centre(piece.origin, piece.image.size());
                    commands.spawn((
                        Sprite::from_image(images.add(piece.image)),
                        Transform::from_translation(centre.extend(0.0)),
                        Visibility::Visible,
                        RenderLayers::layer(PARCHMENT_LAYER),
                        ParchmentMapPiece,
                    ));
                }
                let overview = shrink_nearest(&picture, OVERVIEW_SHRINK);
                let covers = overview.size() * OVERVIEW_SHRINK;
                commands.spawn((
                    Sprite {
                        image: images.add(overview),
                        custom_size: Some(covers.as_vec2()),
                        ..default()
                    },
                    Transform::from_translation(rect_centre(UVec2::ZERO, covers).extend(0.0)),
                    Visibility::Hidden,
                    RenderLayers::layer(PARCHMENT_LAYER),
                    ParchmentOverviewPiece,
                ));
            }
            Err(error) => error!("{error}"),
        }
        state.parchment_spawned = true;
    }

    let (Some(game), Some(spots)) = (game, spots) else {
        return;
    };
    let current = generation.0;
    let needs_marks = state.parchment_marks_generation != Some(current) || layout.is_changed();
    if !needs_marks {
        return;
    }
    for entity in old_roads.iter().chain(&old_dots).chain(&old_party) {
        commands.entity(entity).despawn();
    }
    let world = &game.0;
    let scale = strategy.zoom.map_scale();
    let layer = RenderLayers::layer(PARCHMENT_LAYER);
    let roads = ground.as_deref().map(|g| &g.gen.roads);

    // Draw road lines on the parchment layer (using shaped segments when available).
    for (_, pts) in road_polylines(world, &spots, roads) {
        for pair in pts.windows(2) {
            let line = segment(map_to_world(pair[0]), map_to_world(pair[1]));
            commands.spawn((
                Sprite::from_color(Color::srgb(0.35, 0.24, 0.14), Vec2::new(line.length, 1.0)),
                Transform::from_translation(line.centre.extend(1.0))
                    .with_rotation(Quat::from_rotation_z(line.angle))
                    .with_scale(Vec3::new(1.0, scale, 1.0)),
                layer.clone(),
                ParchmentRoadLine,
                ParchmentKeepsWidth,
            ));
        }
    }
    for (index, &spot) in spots.0.iter().enumerate() {
        let pos = map_to_world(spot);
        commands
            .spawn((
                Sprite::from_color(Color::srgb(0.93, 0.87, 0.7), Vec2::splat(3.0)),
                Transform::from_translation(pos.extend(2.0))
                    .with_scale(Vec3::new(scale, scale, 1.0)),
                layer.clone(),
                ParchmentPlaceDot(PlaceId(index as u32)),
                ParchmentKeepsSize,
            ))
            .with_child((
                Sprite::from_color(Color::srgb(0.08, 0.06, 0.05), Vec2::splat(5.0)),
                Transform::from_xyz(0.0, 0.0, -0.1),
                layer.clone(),
            ));
    }
    let party_pos = map_to_world(party_map_point(world, &spots, roads));
    commands
        .spawn((
            Sprite::from_color(Color::srgb(0.85, 0.18, 0.15), Vec2::splat(5.0)),
            Transform::from_translation(party_pos.extend(3.0))
                .with_scale(Vec3::new(scale, scale, 1.0)),
            layer.clone(),
            ParchmentPartyMarker,
            ParchmentKeepsSize,
        ))
        .with_child((
            Sprite::from_color(Color::srgb(0.08, 0.06, 0.05), Vec2::splat(7.0)),
            Transform::from_xyz(0.0, 0.0, -0.1),
            layer,
        ));
    state.parchment_marks_generation = Some(current);
}
