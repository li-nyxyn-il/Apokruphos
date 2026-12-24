//! Roads as part of the ground: the party leaves a town by its gate without
//! naming a road, takes whichever road it walks onto, comes into towns by
//! their gates, and travels on the map from where it stands.

mod common;
use std::collections::{BTreeMap, VecDeque};

use common::FIRST_LEG;
use varif_core::chunk::cells_join;
use varif_core::{
    load_world, parse_world_file, quickest_way, travel_toward, Bubble, Chunk, ChunkCoord, Command,
    CommandError, Distance, GameMinutes, Journey, OffRoad, PlaceId, RoadLine, World, WorldCell,
    WorldGen, WorldMaps, STAMP,
};

fn placeholder_maps() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap()
}

/// The real world with no encounters: these tests are about the way.
fn quiet() -> (World, WorldGen) {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    let gen = WorldGen::new(
        world.game_seed(),
        &parse_world_file(FIRST_LEG).unwrap(),
        placeholder_maps(),
    );
    (world, gen)
}

fn place(world: &World, key: &str) -> PlaceId {
    world.find_place(key).unwrap()
}

/// Puts the party at the gate of `from` that faces the road to `to`.
fn at_the_gate(world: &mut World, from: &str, to: &str) {
    let at = place(world, from);
    world.party_site = world.place(at).unwrap().gate_for(Some(to));
    world.party_at = at;
    world.party_pos = None;
    world.town_walk = None;
    world.journey = None;
    world.off_road = None;
    for member in world.people.iter_mut().filter(|p| p.in_party) {
        member.at = at;
    }
}

/// Puts the party `walked` along the road from `from` to `to`.
fn on_the_road(world: &mut World, from: &str, to: &str, walked: u32) {
    let (a, b) = (place(world, from), place(world, to));
    let road = *world.road_between(a, b).unwrap();
    at_the_gate(world, from, to);
    world.party_site = None;
    world.journey = Some(Journey {
        from: a,
        to: b,
        length: road.length,
        walked: Distance::from_walk_minutes(walked),
        encounter_chance: road.encounter_chance,
        last_encounter_roll: None,
    });
}

/// Puts the party in open country at `cell`, having left the road from
/// `from` to `to`.
fn off_the_road(world: &mut World, from: &str, to: &str, cell: WorldCell) {
    on_the_road(world, from, to, 1);
    let left = world.journey.take().unwrap();
    world.off_road = Some(OffRoad {
        stepped_off: None,
        cell,
        left,
        carry: 0,
        last_encounter_roll: None,
    });
}

/// The world's cells, generated as they are looked at.
struct Ground<'a> {
    gen: &'a WorldGen,
    chunks: BTreeMap<ChunkCoord, Chunk>,
}

impl Ground<'_> {
    fn cell(&mut self, c: WorldCell) -> (i16, u8) {
        let (x, y) = c.in_chunk();
        let chunk = self
            .chunks
            .entry(c.chunk())
            .or_insert_with(|| self.gen.chunk(c.chunk()));
        (chunk.height(x, y), chunk.flags(x, y))
    }

    /// A shortest walk from `start` to the first cell that `goal` takes,
    /// over the cells that `allowed` takes.
    fn walk(
        &mut self,
        start: WorldCell,
        allowed: impl Fn(WorldCell, u8) -> bool,
        goal: impl Fn(WorldCell, u8) -> bool,
    ) -> Vec<WorldCell> {
        let mut parent = BTreeMap::from([(start, start)]);
        let mut queue = VecDeque::from([start]);
        while let Some(c) = queue.pop_front() {
            let here = self.cell(c);
            if c != start && goal(c, here.1) {
                let mut path = vec![c];
                while *path.last().unwrap() != start {
                    path.push(parent[path.last().unwrap()]);
                }
                path.reverse();
                return path;
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = c.offset(dx, dy);
                if parent.contains_key(&n) {
                    continue;
                }
                let there = self.cell(n);
                if allowed(n, there.1) && cells_join(here, there) {
                    parent.insert(n, c);
                    queue.push_back(n);
                }
            }
        }
        panic!("no way from {start:?}");
    }
}

fn ground(gen: &WorldGen) -> Ground<'_> {
    Ground {
        gen,
        chunks: BTreeMap::new(),
    }
}

/// Steps the party along `path`, whose first cell it stands on, with no
/// creatures about.
fn walk(bubble: &mut Bubble, world: &mut World, gen: &WorldGen, path: &[WorldCell]) {
    assert_eq!(bubble.party, path[0]);
    for &cell in &path[1..] {
        bubble.mobs.clear();
        bubble
            .step(world, gen, cell)
            .unwrap_or_else(|e| panic!("the step to {cell:?} was refused: {e}"));
        assert_eq!(bubble.party, cell);
    }
}

fn line<'a>(gen: &'a WorldGen, a: &str, b: &str) -> &'a RoadLine {
    gen.roads.line(a, b).unwrap()
}

#[test]
fn a_gate_with_several_roads_lets_the_party_out_onto_either() {
    // Both of Sthepenhall's drawn roads leave by its west gate.
    for (mine, other) in [("falls", "pheo"), ("pheo", "falls")] {
        let (mut world, gen) = quiet();
        at_the_gate(&mut world, "sthepenhall", mine);
        let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
        let (own, not) = (
            line(&gen, "sthepenhall", mine),
            line(&gen, "sthepenhall", other),
        );
        // Along the road to a cell that is only its own.
        let path = ground(&gen).walk(
            bubble.party,
            |c, _| own.touches(c),
            |c, _| own.touches(c) && !not.touches(c),
        );
        walk(&mut bubble, &mut world, &gen, &path);
        let journey = world.journey.expect("on a road");
        assert_eq!(
            (journey.from, journey.to),
            (place(&world, "sthepenhall"), place(&world, mine))
        );
        assert_eq!(bubble.walked(&world, &gen).unwrap(), Some(journey.walked));
        // And back the way it came, into the town.
        let back: Vec<_> = path.iter().rev().copied().collect();
        walk(&mut bubble, &mut world, &gen, &back);
        assert_eq!((world.journey, world.off_road), (None, None));
        assert_eq!(world.party_at, place(&world, "sthepenhall"));
    }
}

#[test]
fn a_party_walks_out_of_town_into_open_country_and_back_in_by_the_gate() {
    let (mut world, gen) = quiet();
    at_the_gate(&mut world, "sthepenhall", "falls");
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let gate = bubble.party;
    let mut land = ground(&gen);
    let out = land.walk(
        gate,
        |_, flags| flags & STAMP == 0,
        |c, _| c.x.abs_diff(gate.x) + c.y.abs_diff(gate.y) > 30 && !gen.roads.is_road(c),
    );
    walk(&mut bubble, &mut world, &gen, &out);
    assert_eq!(world.off_road.unwrap().cell, *out.last().unwrap());
    let back: Vec<_> = out.iter().rev().copied().collect();
    walk(&mut bubble, &mut world, &gen, &back);
    assert_eq!((world.journey, world.off_road), (None, None));
    assert_eq!(world.party_at, place(&world, "sthepenhall"));
    // On through the streets, a cell at a time.
    let inside = land.walk(
        gate,
        |_, flags| flags & STAMP != 0,
        |c, _| c.x.abs_diff(gate.x) + c.y.abs_diff(gate.y) > 8,
    );
    walk(&mut bubble, &mut world, &gen, &inside);
    assert_eq!(world.party_at, place(&world, "sthepenhall"));
    assert_eq!(
        Bubble::drop_in(&world, &gen).unwrap().party,
        *inside.last().unwrap(),
        "the world knows where in the town the party is"
    );
}

#[test]
fn a_party_in_open_country_joins_a_road_it_did_not_leave() {
    let (mut world, gen) = quiet();
    // Beside the road to Pheo, having left the road to the falls.
    let pheo = line(&gen, "sthepenhall", "pheo");
    let falls = line(&gen, "sthepenhall", "falls");
    let at = pheo.points[pheo.points.len() / 2];
    let mut land = ground(&gen);
    let mut path = land.walk(at, |_, _| true, |c, _| !gen.roads.is_road(c));
    path.reverse();
    let until = path.iter().position(|&c| gen.roads.is_road(c)).unwrap();
    path.truncate(until + 1);
    let joined = *path.last().unwrap();
    assert!(pheo.touches(joined) && !falls.touches(joined));
    off_the_road(&mut world, "sthepenhall", "falls", path[0]);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    walk(&mut bubble, &mut world, &gen, &path);
    let journey = world.journey.expect("on the road");
    let ends = [journey.from, journey.to];
    assert!(ends.contains(&place(&world, "pheo")) && ends.contains(&place(&world, "sthepenhall")));
    // Half way along, not at its start.
    let (walked, length) = (journey.walked.walk_minutes(), journey.length.walk_minutes());
    assert!((length / 4..length * 3 / 4).contains(&walked), "{walked}");
}

#[test]
fn map_travel_joins_the_road_where_that_is_quickest_not_at_its_start() {
    let (mut world, gen) = quiet();
    let road = line(&gen, "yhlgrym", "atzhaim");
    let middle = road.points[road.points.len() / 2];
    let atzhaim = place(&world, "atzhaim");
    let length = {
        let r = world.road_between(place(&world, "yhlgrym"), atzhaim);
        r.unwrap().length.walk_minutes()
    };
    for (away, near) in [((300, 200), true), ((-9000, -6000), false)] {
        let cell = middle.offset(away.0, away.1);
        off_the_road(&mut world, "yhlgrym", "atzhaim", cell);
        let way = quickest_way(&world, &gen, atzhaim).expect("a way");
        assert_eq!(way.to, atzhaim);
        assert!(way.walked.walk_minutes() > length / 4, "{away:?}: {way:?}");
        assert_eq!(way.legs.len() == 1, near);
        let start = world.absolute_minute();
        travel_toward(&mut world, &gen, atzhaim, GameMinutes::from_hours(6)).unwrap();
        // An order's worth of time, and out on the road or on the way to it.
        assert!(world.absolute_minute() - start <= 6 * 60 + 40);
        assert_ne!(world.party_at, atzhaim);
        if near {
            let journey = world.journey.expect("on the road");
            assert_eq!(journey.to, atzhaim);
            assert!(journey.walked > way.walked);
        }
    }
}

#[test]
fn map_travel_turns_back_on_the_road_when_that_is_the_quicker_way() {
    let (mut world, gen) = quiet();
    let (yhlgrym, atzhaim) = (place(&world, "yhlgrym"), place(&world, "atzhaim"));
    on_the_road(&mut world, "yhlgrym", "atzhaim", 600);
    let way = quickest_way(&world, &gen, yhlgrym).unwrap();
    assert_eq!((way.to, way.legs.len()), (yhlgrym, 0));
    let onward = quickest_way(&world, &gen, atzhaim).unwrap();
    assert_eq!((onward.to, onward.walked.walk_minutes()), (atzhaim, 600));
    travel_toward(&mut world, &gen, yhlgrym, GameMinutes::new(100)).unwrap();
    assert_eq!(world.journey.unwrap().to, yhlgrym);
    assert_eq!(world.journey.unwrap().left().walk_minutes(), 500);
}

#[test]
fn a_refused_order_from_open_country_changes_nothing() {
    let (mut world, gen) = quiet();
    let cell = line(&gen, "yhlgrym", "atzhaim").points[3].offset(200, 200);
    off_the_road(&mut world, "yhlgrym", "atzhaim", cell);
    common::travel_by(&mut world, varif_core::TravelMode::Horse);
    let atzhaim = place(&world, "atzhaim");
    let before = world.clone();
    assert_eq!(
        travel_toward(&mut world, &gen, atzhaim, GameMinutes::from_hours(1)),
        Err(CommandError::NotOnFoot)
    );
    assert_eq!(world, before);
    // In a town there is no way to work out: the plain order serves.
    at_the_gate(&mut world, "yhlgrym", "atzhaim");
    assert_eq!(quickest_way(&world, &gen, atzhaim), None);
}

#[test]
fn turning_back_from_the_map_walks_the_road_back() {
    let (mut world, _) = quiet();
    let yhlgrym = place(&world, "yhlgrym");
    on_the_road(&mut world, "yhlgrym", "atzhaim", 60);
    world
        .apply(Command::Travel {
            to: yhlgrym,
            time: GameMinutes::from_hours(4),
        })
        .unwrap();
    assert_eq!((world.journey, world.party_at), (None, yhlgrym));
}
