//! The mark of the camp the party left standing (plan track T6), on the 3D
//! strategy map and on the parchment. It can be picked as a place can.

use super::*;
use varif_core::StandingCamp;

/// The standing camp's 3D token.
#[derive(Component)]
pub struct StrategyCampToken;

/// The standing camp's mark on the parchment.
#[derive(Component)]
pub struct ParchmentCampMark;

/// Map pixel position of the camp the party left standing, if there is one.
/// While its company is on the way to the party, where it set out from.
pub fn camp_map_point(
    world: &VarifWorld,
    spots: &StrategySpots,
    roads: Option<&RoadNet>,
) -> Option<Vec2> {
    let stands = world.standing_camp.as_ref()?.stands;
    let spot = Spot::of(stands.at, stands.journey, stands.off_road);
    Some(spot_map_point(spot, world, spots, roads))
}

/// What the map says of the camp, picked as the destination or not.
/// PLACEHOLDER words.
pub(super) fn camp_line(world: &VarifWorld, camp: &StandingCamp, picked: bool) -> String {
    let people = match world.camp_people().len() {
        0 => "nobody in it".to_string(),
        1 => "1 person".to_string(),
        n => format!("{n} people"),
    };
    let food = match world.camp_stores().map(|stores| stores.food_days) {
        Some(days) if !world.camp_people().is_empty() => {
            let s = if days == 1 { "" } else { "s" };
            format!(", food for {days} day{s}")
        }
        _ => String::new(),
    };
    let how = if camp.coming.is_some() {
        ", on the way to you"
    } else {
        ""
    };
    let called = if picked {
        "Selected: your camp"
    } else {
        "Your camp"
    };
    format!("{called}: {people}{food}{how}")
}

/// What the camp's marks follow.
#[derive(SystemParam)]
pub(crate) struct CampMarkReads<'w> {
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    origin: Option<Res<'w, GroundOrigin>>,
    spots: Option<Res<'w, StrategySpots>>,
    material: Option<Res<'w, TerrainMaterial>>,
    tokens: Option<Res<'w, StrategyTokenMeshes>>,
    strategy: Res<'w, StrategyView>,
}

/// Which entities `tokens` reads.
pub(super) type CampTokenFilter = (With<StrategyCampToken>, Without<ParchmentCampMark>);

/// Sets the camp's marks on both maps while one stands, and takes them off
/// once it does not.
pub(crate) fn mark_the_camp(
    mut commands: Commands,
    reads: CampMarkReads,
    mut tokens: Query<(Entity, &mut Transform, &mut Visibility), CampTokenFilter>,
    mut marks: Query<(Entity, &mut Transform), With<ParchmentCampMark>>,
) {
    let roads = reads.ground.as_deref().map(|g| &g.gen.roads);
    let at = (reads.game.as_deref())
        .zip(reads.spots.as_deref())
        .filter(|_| reads.strategy.active)
        .and_then(|(game, spots)| camp_map_point(&game.0, spots, roads));
    let Some(at) = at else {
        for entity in tokens.iter().map(|t| t.0).chain(marks.iter().map(|m| m.0)) {
            commands.entity(entity).despawn();
        }
        return;
    };

    if let (Some(origin), Some(material), Some(meshes)) =
        (&reads.origin, &reads.material, &reads.tokens)
    {
        let across = reads.strategy.zoom.metres_per_pixel();
        let place = Transform::from_translation(map_to_world_pos(at, STRATEGY_CAMP_Y, **origin))
            .with_scale(Vec3::new(across, TOKEN_HEIGHT_METRES, across));
        let shown = overlay_visibility(&reads.strategy);
        if let Some((_, mut transform, mut visibility)) = tokens.iter_mut().next() {
            transform.set_if_neq(place);
            visibility.set_if_neq(shown);
        } else {
            commands.spawn((
                Mesh3d(meshes.camp.clone()),
                MeshMaterial3d(material.0.clone()),
                place,
                SurfaceObjectId(SURFACE_ID_STRATEGY_CAMP),
                shown,
                StrategyCampToken,
            ));
        }
    }

    let scale = reads.strategy.zoom.map_scale();
    let place = Transform::from_translation(map_to_world(at).extend(2.5))
        .with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_4))
        .with_scale(Vec3::new(scale, scale, 1.0));
    if let Some((_, mut transform)) = marks.iter_mut().next() {
        transform.set_if_neq(place);
    } else {
        let layer = RenderLayers::layer(PARCHMENT_LAYER);
        commands
            .spawn((
                Sprite::from_color(Color::srgb(0.95, 0.55, 0.15), Vec2::splat(4.0)),
                place,
                layer.clone(),
                ParchmentCampMark,
            ))
            .with_child((
                Sprite::from_color(Color::srgb(0.08, 0.06, 0.05), Vec2::splat(6.0)),
                Transform::from_xyz(0.0, 0.0, -0.1),
                layer,
            ));
    }
}
