//! The 3D strategy marks: terrain, roads, places and the party.

use super::*;

/// What the 3D strategy marks follow: the world, the ground, the spots, the
/// picked place, the playback and the token meshes.
#[derive(SystemParam)]
pub(crate) struct StrategyVisualState<'w> {
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    origin: Option<Res<'w, GroundOrigin>>,
    spots: Option<Res<'w, StrategySpots>>,
    selected: Res<'w, SelectedPlace>,
    queue: Option<Res<'w, PlaybackQueue>>,
    token_meshes: Option<Res<'w, StrategyTokenMeshes>>,
}

/// Which entities `terrain_tf` reads.
pub(super) type TerrainTfFilter = (
    With<StrategyTerrain>,
    Without<StrategyRoadMesh>,
    Without<StrategyPlaceToken>,
    Without<StrategyPartyToken>,
);

/// Which entities `road_tf` reads.
pub(super) type RoadTfFilter = (
    With<StrategyRoadMesh>,
    Without<StrategyTerrain>,
    Without<StrategyPlaceToken>,
    Without<StrategyPartyToken>,
);

/// Which entities `place_tokens` reads.
pub(super) type PlaceTokensFilter = (
    Without<StrategyTerrain>,
    Without<StrategyRoadMesh>,
    Without<StrategyPartyToken>,
);

/// Which entities `party_tokens` reads.
pub(super) type PartyTokensFilter = (
    With<StrategyPartyToken>,
    Without<StrategyTerrain>,
    Without<StrategyRoadMesh>,
    Without<StrategyPlaceToken>,
);

/// The 3D strategy map's terrain, roads and tokens.
#[derive(SystemParam)]
pub(crate) struct StrategyMarks<'w, 's> {
    terrain_tf: Query<'w, 's, &'static mut Transform, TerrainTfFilter>,
    road_tf: Query<'w, 's, &'static mut Transform, RoadTfFilter>,
    place_tokens: Query<
        'w,
        's,
        (
            &'static StrategyPlaceToken,
            &'static mut Transform,
            &'static mut Mesh3d,
        ),
        PlaceTokensFilter,
    >,
    party_tokens: Query<'w, 's, &'static mut Transform, PartyTokensFilter>,
}

/// Keeps strategy 3D meshes anchored to `GroundOrigin`, scales tokens for the
/// active zoom tier, highlights the selected place, and follows the party.
pub(crate) fn update_strategy_3d_visuals(
    strategy: Res<StrategyView>,
    strategy_visual_state: StrategyVisualState,
    strategy_marks: StrategyMarks,
) {
    let StrategyMarks {
        mut terrain_tf,
        mut road_tf,
        mut place_tokens,
        mut party_tokens,
    } = strategy_marks;
    let StrategyVisualState {
        game,
        ground,
        origin,
        spots,
        selected,
        queue,
        token_meshes,
    } = strategy_visual_state;
    let Some(origin) = origin.map(|o| *o) else {
        return;
    };
    let roads = ground.as_deref().map(|g| &g.gen.roads);

    let terrain_pos = map_to_world_pos(MAP_CENTRE, 0.0, origin);
    for mut tf in &mut terrain_tf {
        if tf.translation != terrain_pos {
            tf.translation = terrain_pos;
        }
    }
    let road_pos = map_to_world_pos(MAP_CENTRE, STRATEGY_ROAD_Y, origin);
    for mut tf in &mut road_tf {
        if tf.translation != road_pos {
            tf.translation = road_pos;
        }
    }

    let scale_xz = strategy.zoom.metres_per_pixel();
    let wanted_scale = Vec3::new(scale_xz, TOKEN_HEIGHT_METRES, scale_xz);
    if let Some(spots) = spots.as_deref() {
        for (token, mut tf, mut mesh) in &mut place_tokens {
            let wanted_pos = map_to_world_pos(spots.of(token.0), STRATEGY_PLACE_Y, origin);
            if tf.translation != wanted_pos {
                tf.translation = wanted_pos;
            }
            if tf.scale != wanted_scale {
                tf.scale = wanted_scale;
            }
            if let Some(token_meshes) = token_meshes.as_deref() {
                let wanted_mesh = if selected.0 == Some(token.0) {
                    &token_meshes.place_selected
                } else {
                    &token_meshes.place_normal
                };
                if mesh.0 != *wanted_mesh {
                    mesh.0 = wanted_mesh.clone();
                }
            }
        }
    }

    if let (Some(game), Some(spots)) = (game.as_deref(), spots.as_deref()) {
        let party_map = match queue.as_deref() {
            Some(queue) => spot_map_point(queue.0.shown.spot, &game.0, spots, roads),
            None => party_map_point(&game.0, spots, roads),
        };
        let wanted_party = map_to_world_pos(party_map, STRATEGY_PARTY_Y, origin);
        for mut tf in &mut party_tokens {
            if tf.translation != wanted_party {
                tf.translation = wanted_party;
            }
            if tf.scale != wanted_scale {
                tf.scale = wanted_scale;
            }
        }
    }
}
