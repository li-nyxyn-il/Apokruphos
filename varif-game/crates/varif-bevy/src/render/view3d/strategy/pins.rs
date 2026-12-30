//! The marks on the player's map and the point they are making for
//! ([`crate::game::marks`]), on the 3D strategy map and on the parchment.

use super::*;
use crate::game::marks::{bearing_name, Pin, SelectedPin};

/// Marks a mark or a pin on either map.
#[derive(Component)]
pub struct DrawnPin;

/// How long the strokes of a mark's cross are on the parchment, and how wide,
/// in canvas pixels. PLACEHOLDER shape.
const CROSS: Vec2 = Vec2::new(9.0, 2.0);

/// Every mark on the player's map, by its key, and where it is in map pixels.
pub(super) fn mark_points(world: &VarifWorld) -> impl Iterator<Item = (&str, Vec2)> {
    let marks = world.known.marks.values();
    marks.map(|mark| (mark.key.as_str(), world_cell_to_map(mark.at.cell())))
}

/// The world cell at a point of the map: [`world_cell_to_map`] the other way.
pub fn map_point_to_cell(map: Vec2) -> WorldCell {
    let cell = |v: f32| {
        let side = f64::from(CELLS_PER_MAP_CELL);
        ((f64::from(v) + 0.5) * side).round() as i32
    };
    WorldCell::new(cell(map.x), cell(map.y))
}

/// What a point of the world is called on the map: its ground, if it is a
/// mountain, and how far it is from the nearest place. PLACEHOLDER words.
pub fn point_name(
    world: &VarifWorld,
    spots: &StrategySpots,
    gen: Option<&WorldGen>,
    cell: WorldCell,
) -> String {
    let at = world_cell_to_map(cell);
    let nearest = (spots.0.iter().zip(&world.places))
        .min_by(|a, b| a.0.distance(at).total_cmp(&b.0.distance(at)));
    let bearing = nearest.map_or("a far place".to_string(), |(spot, place)| {
        let way = (at - *spot).as_dvec2() * f64::from(CELLS_PER_MAP_CELL);
        bearing_name(&place.name, (way.x, way.y))
    });
    let mountain = gen.is_some_and(|gen| {
        let key = gen.maps.biome_at(cell);
        let mut biomes = gen.maps.table.biomes.iter();
        biomes.any(|biome| biome.mountain && Some(biome.key.as_str()) == key)
    });
    if mountain {
        format!("Mountain {bearing}")
    } else {
        let mut letters = bearing.chars();
        let first = letters.next().map(|c| c.to_uppercase().to_string());
        first.unwrap_or_default() + letters.as_str()
    }
}

/// What a tap on the map at `point` picks where there is no place: the
/// nearest mark within `radius` of it, or the point itself, or nothing when it
/// is the pin already there.
pub(super) fn pin_at(
    world: &VarifWorld,
    spots: &StrategySpots,
    gen: Option<&WorldGen>,
    pin: &SelectedPin,
    (point, radius): (Vec2, f32),
) -> Option<Pin> {
    let mark = mark_points(world)
        .map(|(key, at)| (at.distance(point), key))
        .filter(|(far, _)| *far <= radius)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, key)) = mark {
        return Some(Pin::Mark(key.to_string()));
    }
    if let Some(Pin::Point { cell, .. }) = &pin.0 {
        if world_cell_to_map(*cell).distance(point) <= radius {
            return None;
        }
    }
    let inside = Rect::new(0.0, 0.0, MAP_WIDTH as f32, MAP_HEIGHT as f32);
    let cell = map_point_to_cell(point);
    inside.contains(point).then(|| Pin::Point {
        cell,
        name: point_name(world, spots, gen, cell),
    })
}

/// What the drawn pins follow.
#[derive(SystemParam)]
pub(crate) struct PinReads<'w> {
    game: Option<Res<'w, GameWorld>>,
    pin: Res<'w, SelectedPin>,
    origin: Option<Res<'w, GroundOrigin>>,
    material: Option<Res<'w, TerrainMaterial>>,
    tokens: Option<Res<'w, StrategyTokenMeshes>>,
    strategy: Res<'w, StrategyView>,
}

/// What the pins were last drawn for.
#[derive(Clone, PartialEq)]
pub(crate) struct PinsDrawn {
    at: Vec<(Vec2, bool)>,
    zoom: StrategyZoom,
    relief: bool,
    origin: Option<GroundOrigin>,
}

/// Draws the marks and the pin while the map is up: each a cross, the picked
/// one brighter.
pub(crate) fn draw_the_pins(
    mut commands: Commands,
    reads: PinReads,
    old: Query<Entity, With<DrawnPin>>,
    mut drawn: Local<Option<PinsDrawn>>,
) {
    let strategy = &reads.strategy;
    let wanted = (reads.game.as_deref())
        .filter(|_| strategy.open())
        .map(|game| {
            let marks = mark_points(&game.0).map(|(key, at)| (at, reads.pin.is_mark(key)));
            let point = match &reads.pin.0 {
                Some(Pin::Point { cell, .. }) => Some((world_cell_to_map(*cell), true)),
                _ => None,
            };
            PinsDrawn {
                at: marks.chain(point).collect(),
                zoom: strategy.zoom,
                relief: !strategy.parchment,
                origin: reads.origin.as_deref().copied(),
            }
        });
    if *drawn == wanted {
        return;
    }
    for entity in &old {
        commands.entity(entity).despawn();
    }
    let scale = strategy.zoom.map_scale();
    for &(at, picked) in wanted.iter().flat_map(|wanted| &wanted.at) {
        if let (true, Some(origin), Some(material), Some(tokens)) = (
            !strategy.parchment,
            reads.origin.as_deref(),
            reads.material.as_deref(),
            reads.tokens.as_deref(),
        ) {
            let across = strategy.zoom.metres_per_pixel();
            commands.spawn((
                Mesh3d(match picked {
                    true => tokens.place_selected.clone(),
                    false => tokens.mark.clone(),
                }),
                MeshMaterial3d(material.0.clone()),
                Transform::from_translation(map_to_world_pos(at, STRATEGY_CAMP_Y, *origin))
                    .with_scale(Vec3::new(across, TOKEN_HEIGHT_METRES, across)),
                SurfaceObjectId(SURFACE_ID_STRATEGY_MARK),
                DrawnPin,
            ));
            continue;
        }
        let ink = if picked {
            Color::srgb(0.85, 0.12, 0.06)
        } else {
            Color::srgb(0.36, 0.1, 0.08)
        };
        let layer = RenderLayers::layer(PARCHMENT_LAYER);
        for (paper, ink) in [(2.0, Color::srgb(0.95, 0.88, 0.7)), (0.0, ink)] {
            for turn in [1.0, -1.0] {
                let quarter = std::f32::consts::FRAC_PI_4 * turn;
                commands.spawn((
                    Sprite::from_color(ink, CROSS + paper),
                    // Over the places' dots and under the party.
                    Transform::from_translation(map_to_world(at).extend(2.6 - paper * 0.02))
                        .with_rotation(Quat::from_rotation_z(quarter))
                        .with_scale(Vec3::new(scale, scale, 1.0)),
                    layer.clone(),
                    DrawnPin,
                ));
            }
        }
    }
    *drawn = wanted;
}
