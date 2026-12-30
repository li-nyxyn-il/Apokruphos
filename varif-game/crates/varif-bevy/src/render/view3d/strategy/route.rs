//! The way to the picked place, inked on the map before the party sets out.

use super::*;
use crate::game::marks::SelectedPin;
use crate::game::travel::next_travel;
use varif_core::{
    quickest_way, way_across, Distance, GameMinutes, Journey, OffRoad, Terrain, TravelMode,
    QUARTERS_PER_MINUTE,
};

/// How wide the inked way is, in canvas pixels. PLACEHOLDER.
const ROUTE_WIDTH: f32 = 2.0;

/// The way the party would take, drawn and measured.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlannedWay {
    /// Where it runs, in map pixels, from where the party stands.
    pub points: Vec<Vec2>,
    /// How long it is, when it is all by road.
    pub length: Option<Distance>,
    pub time: GameMinutes,
    /// It goes across country, on foot whatever the party rides, and whether
    /// it ends short of the point picked.
    pub across: Option<bool>,
}

/// The way to the place picked on the map, if there is one, and what it was
/// worked out from.
#[derive(Resource, Default)]
pub struct MapRoute {
    of: Option<RouteKey>,
    pub way: Option<PlannedWay>,
}

/// Everything a way depends on that can change under the map.
type RouteKey = (
    u32,
    Goal,
    (PlaceId, Option<Journey>, Option<OffRoad>),
    TravelMode,
    bool,
);

/// Where a way goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    Place(PlaceId),
    Point(WorldCell),
}

/// A line of the inked way on [`PARCHMENT_LAYER`].
#[derive(Component)]
pub struct ParchmentRouteLine;

impl PlannedWay {
    /// What the HUD says of it. PLACEHOLDER words.
    pub fn words(&self, mode: TravelMode) -> String {
        let how = match mode {
            _ if self.across.is_some() => "on foot, across country",
            TravelMode::OnFoot => "on foot",
            TravelMode::Horse => "riding",
            TravelMode::Caravan => "by wagon",
        };
        // Nobody reckons a day's road to the minute.
        let to = if self.time.minutes() < 4 * 60 { 15 } else { 60 };
        let about = GameMinutes::new(self.time.minutes().div_ceil(to) * to);
        let near = match self.across {
            Some(true) => ", as near as you can come",
            _ => "",
        };
        match self.length {
            Some(length) => format!("{length}, about {about} {how}"),
            None => format!("about {about} {how}{near}"),
        }
    }
}

/// The road from `a` to `b` on the map, from `share` of the way along it.
fn along(
    world: &VarifWorld,
    spots: &StrategySpots,
    roads: Option<&RoadNet>,
    (a, b): (PlaceId, PlaceId),
    share: f32,
) -> Vec<Vec2> {
    let line = roads.and_then(|net| {
        let (a, b) = (world.place(a)?, world.place(b)?);
        let line = net.line(&a.key, &b.key)?;
        Some(road_line_map_points(line, &a.key)).filter(|points| points.len() >= 2)
    });
    let points = line.unwrap_or_else(|| vec![spots.of(a), spots.of(b)]);
    let whole: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = whole * share.clamp(0.0, 1.0);
    let mut way = vec![point_along_polyline(&points, share)];
    for pair in points.windows(2) {
        let length = pair[0].distance(pair[1]);
        if left < length {
            way.push(pair[1]);
        }
        left = (left - length).max(0.0);
    }
    way
}

/// The way the party would take from where it stands to `wanted`, as
/// pressing Travel would have it go.
pub fn planned_way(
    world: &VarifWorld,
    spots: &StrategySpots,
    gen: Option<&WorldGen>,
    wanted: PlaceId,
) -> Option<PlannedWay> {
    let roads = gen.map(|gen| &gen.roads);
    let mut way = PlannedWay::default();
    // The road under way, how much of it is walked, and the stops after it.
    let (first, onward) = match (world.away() && world.ride.is_none(), gen) {
        (true, Some(gen)) => {
            let quickest = quickest_way(world, gen, wanted)?;
            way.time =
                GameMinutes::new((quickest.quarters / u64::from(QUARTERS_PER_MINUTE)) as u32);
            let road = (quickest.from, quickest.to, quickest.walked);
            if quickest.legs.is_empty() {
                way.length = Some(Distance::ZERO);
            } else {
                way.points.push(party_map_point(world, spots, roads));
            }
            let onward = if quickest.to == wanted {
                Vec::new()
            } else {
                world.shortest_route(quickest.to, wanted)?.stops
            };
            (Some(road), onward)
        }
        _ => {
            let mut stops = Vec::new();
            next_travel(world, &mut stops, Some(wanted)).ok()?;
            way.length = Some(Distance::ZERO);
            let road = world.journey.map(|journey| {
                if stops.first() == Some(&journey.from) && stops.first() != Some(&journey.to) {
                    (journey.to, journey.from, journey.left())
                } else {
                    (journey.from, journey.to, journey.walked)
                }
            });
            if road.is_some() {
                stops.remove(0);
            }
            (road, stops)
        }
    };
    let mut here = world.party_at;
    let mut measured = Distance::ZERO;
    let mut walk = |way: &mut PlannedWay, a: PlaceId, b: PlaceId, walked: Distance| {
        let length = world.road_between(a, b)?.length;
        let share = walked.walk_minutes() as f32 / length.walk_minutes().max(1) as f32;
        way.points.extend(along(world, spots, roads, (a, b), share));
        measured += length - walked;
        Some(())
    };
    if let Some((from, to, walked)) = first {
        walk(&mut way, from, to, walked)?;
        here = to;
    }
    for stop in onward {
        walk(&mut way, here, stop, Distance::ZERO)?;
        here = stop;
    }
    way.length = way.length.map(|_| measured);
    if way.time.is_zero() {
        way.time = world.travel_mode.time_for(Terrain::Road, measured);
    }
    (way.points.len() >= 2).then_some(way)
}

/// The way across country from where the party stands to a point.
fn way_to_point(
    world: &VarifWorld,
    spots: &StrategySpots,
    gen: &WorldGen,
    to: WorldCell,
) -> Option<PlannedWay> {
    if world.ride.is_some() {
        return None;
    }
    let way = way_across(world, gen, to)?;
    let here = party_map_point(world, spots, Some(&gen.roads));
    let legs = way.legs.iter().map(|leg| world_cell_to_map(leg.cell));
    Some(PlannedWay {
        points: [here, world_cell_to_map(way.start)]
            .into_iter()
            .chain(legs)
            .collect(),
        length: None,
        time: GameMinutes::new(u32::try_from(way.minutes()).unwrap_or(u32::MAX)),
        across: Some(way.short),
    })
}

/// What the way is worked out from.
#[derive(SystemParam)]
pub(crate) struct RouteReads<'w> {
    strategy: Res<'w, StrategyView>,
    game: Option<Res<'w, GameWorld>>,
    ground: Option<Res<'w, Ground>>,
    spots: Option<Res<'w, StrategySpots>>,
    selected: Res<'w, SelectedPlace>,
    pin: Res<'w, SelectedPin>,
    trip: Option<Res<'w, CampTrip>>,
    queue: Option<Res<'w, PlaybackQueue>>,
    generation: Res<'w, WorldGeneration>,
}

/// Inks the way to the picked place while the map is up and nobody is
/// travelling.
pub(crate) fn ink_the_way(
    mut commands: Commands,
    reads: RouteReads,
    mut route: ResMut<MapRoute>,
    old: Query<Entity, With<ParchmentRouteLine>>,
) {
    let busy = reads.queue.as_deref().is_some_and(|q| q.0.busy());
    let to_camp = reads.trip.as_deref().is_some_and(|trip| trip.bound);
    let wanted = (reads.game.as_deref())
        .zip(reads.spots.as_deref())
        .and_then(|(game, spots)| {
            let place = reads.selected.0.map(Goal::Place);
            let goal = place.or_else(|| reads.pin.cell(&game.0).map(Goal::Point))?;
            Some(((game, spots), goal))
        })
        .filter(|_| reads.strategy.open() && !busy && !to_camp);
    let key = wanted.map(|((game, _), place)| {
        let world = &game.0;
        let stands = (world.party_at, world.journey, world.off_road);
        let rides = world.ride.is_some();
        (reads.generation.0, place, stands, world.travel_mode, rides)
    });
    if route.of == key {
        return;
    }
    for entity in &old {
        commands.entity(entity).despawn();
    }
    let gen = reads.ground.as_deref().map(|ground| &*ground.gen);
    let way = wanted.and_then(|((game, spots), goal)| match goal {
        Goal::Place(to) => planned_way(&game.0, spots, gen, to),
        Goal::Point(to) => way_to_point(&game.0, spots, gen?, to),
    });
    let scale = reads.strategy.zoom.map_scale();
    for pair in way.iter().flat_map(|way| way.points.windows(2)) {
        let line = segment(map_to_world(pair[0]), map_to_world(pair[1]));
        if line.length == 0.0 {
            continue;
        }
        commands.spawn((
            Sprite::from_color(
                Color::srgb(0.62, 0.1, 0.08),
                Vec2::new(line.length, ROUTE_WIDTH),
            ),
            Transform::from_translation(line.centre.extend(1.5))
                .with_rotation(Quat::from_rotation_z(line.angle))
                .with_scale(Vec3::new(1.0, scale, 1.0)),
            RenderLayers::layer(PARCHMENT_LAYER),
            ParchmentRouteLine,
            ParchmentKeepsWidth,
        ));
    }
    *route = MapRoute { of: key, way };
}
