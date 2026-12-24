//! Idling: what people do round the place their schedule has them at, and
//! where that puts them ([`varif_core::idle`]).

use std::collections::BTreeSet;
use varif_core::sandbox::stand_before;
use varif_core::{
    idle_pool, load_world_with, AdvanceKind, CellPos, Command, FactionId, Heritage, IdlePool,
    PersonId, Replay, SiteId, SiteKind, World, BOUT_SECONDS,
};

mod common;

const LOITER_RADIUS: u32 = 4;

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

/// Everyone idling in the place the party is in, with the cell of the site
/// their schedule names.
fn idlers(world: &World) -> Vec<(PersonId, (u32, u32))> {
    (0..world.people.len() as u32)
        .map(PersonId)
        .filter(|&id| world.idle_of(id).is_some())
        .filter_map(|id| {
            let (place, site) = world.current_site(id)?;
            let post = world.place(place)?.site_cell(site?)?;
            (place == world.party_at).then_some((id, post))
        })
        .collect()
}

fn apart(a: (u32, u32), b: (u32, u32)) -> u32 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
}

fn pool(idles: &str) -> IdlePool {
    IdlePool::parse(&format!("(idles: [{idles}])")).unwrap()
}

#[test]
fn the_pool_ships_one_idle_for_everyone_and_has_no_problems() {
    assert_eq!(idle_pool().problems(&world()), Vec::<String>::new());
    let keys: Vec<&str> = idle_pool().idles.iter().map(|i| i.key.as_str()).collect();
    assert_eq!(keys, ["loiter"]);
}

#[test]
fn mistakes_in_the_pool_are_named() {
    let bad = pool(
        r#"(key: "a", name: "", weight: 0, radius: 99),
           (key: "a", name: "A", weight: 1, radius: 1, when: (
               places: ["nowhere"], regions: ["nowhere"], factions: ["nobody"]))"#,
    );
    let problems = IdlePool {
        idles: bad.idles.iter().rev().cloned().collect(),
    }
    .problems(&world())
    .join("\n");
    for part in [
        "listed twice",
        "no name",
        "no weight",
        "farther than",
        "the place \"nowhere\"",
        "the region \"nowhere\"",
        "the faction \"nobody\"",
    ] {
        assert!(problems.contains(part), "{part} in {problems}");
    }
    let only_some = pool(r#"(key: "a", name: "A", weight: 1, radius: 1, when: (sites: [Inn]))"#);
    assert_eq!(
        only_some.problems(&world()).len(),
        1,
        "nothing for the rest"
    );
}

/// Casimir's own example: one of the Ecumenci at a temple has other idles
/// than a pilgrim from Maphlia there, and both share the general ones.
#[test]
fn who_someone_is_and_where_they_are_decide_what_they_may_do() {
    let mut world = world();
    let pool = pool(
        r#"(key: "loiter", name: "Loitering", weight: 100, radius: 4),
           (key: "haggle", name: "Haggling", weight: 1, radius: 2, when: (sites: [Market, Inn])),
           (key: "altar", name: "Tending the altar", weight: 1, radius: 1,
            when: (sites: [Temple], factions: ["ecumenci"])),
           (key: "gawp", name: "Gawping", weight: 1, radius: 3,
            when: (sites: [Temple], heritages: [Maphlian])),
           (key: "local", name: "A local habit", weight: 1, radius: 3,
            when: (places: ["yhlgrym"])),
           (key: "abroad", name: "A habit of the region", weight: 1, radius: 3,
            when: (regions: ["shentzlia", "maphlia", "aphlora", "ptormia"]))"#,
    );
    let place = world.find_place("yhlgrym").unwrap();
    let site = |kind| {
        let sites = &world.place(place).unwrap().sites;
        SiteId(sites.iter().position(|s| s.kind == kind).unwrap() as u32)
    };
    let (temple, market) = (site(SiteKind::Temple), site(SiteKind::Market));
    let ecumenci = FactionId::new("ecumenci");
    let below = world
        .factions
        .iter()
        .find(|f| f.parent.as_ref() == Some(&ecumenci))
        .map(|f| f.id.clone());
    let id = person(&world, "bren");
    let mut keys = |heritage, faction: Option<&FactionId>, site| {
        let sheet = world.people[id.index()].sheet.as_mut().unwrap();
        sheet.heritage = heritage;
        sheet.primary = FactionId::new("none-of-these");
        sheet.secondary = faction.into_iter().cloned().collect();
        let them = world.person(id).unwrap();
        let open = pool.open_to(&world, them, place, site);
        open.iter().map(|i| i.key.clone()).collect::<Vec<_>>()
    };
    let shared = |own: &[&'static str]| {
        let mut all = vec!["loiter"];
        all.extend(own);
        all.extend(["local", "abroad"]);
        all
    };
    let priest = keys(Heritage::Shentzi, Some(&ecumenci), temple);
    assert_eq!(priest, shared(&["altar"]));
    if let Some(below) = &below {
        assert_eq!(keys(Heritage::Shentzi, Some(below), temple), priest);
    }
    let pilgrim = keys(Heritage::Maphlian, None, temple);
    assert_eq!(pilgrim, shared(&["gawp"]));
    let at_market = keys(Heritage::Maphlian, Some(&ecumenci), market);
    assert_eq!(at_market, shared(&["haggle"]));

    // Drawn by weight, from what is open to them only.
    let them = world.person(id).unwrap();
    let drawn = |value| {
        let idle = pool.pick(&world, them, (place, market), value).unwrap();
        idle.key.as_str()
    };
    assert_eq!(drawn(99), "loiter");
    assert_eq!(
        [drawn(100), drawn(101), drawn(102)],
        ["haggle", "local", "abroad"]
    );
    assert_eq!(drawn(103), "loiter");
}

/// Everyone in town with nothing else to do saunters round their post: never
/// far from it, never faster than a saunter, and never long on one cell.
#[test]
fn people_saunter_round_their_post_and_nobody_stands_for_long() {
    let mut world = world();
    let watched = idlers(&world);
    assert!(watched.len() > 5, "{}", watched.len());
    let hour = world.hour;
    let mut visited = vec![BTreeSet::new(); watched.len()];
    let mut last: Vec<CellPos> = Vec::new();
    for _ in 0..20 * BOUT_SECONDS {
        world.let_idle(1);
        let now: Vec<CellPos> = watched
            .iter()
            .map(|&(id, _)| world.npc_pos(id).unwrap())
            .collect();
        for (n, (at, &(id, post))) in now.iter().zip(&watched).enumerate() {
            assert!(apart(at.cell(), post) <= LOITER_RADIUS, "{id:?}");
            if let Some(before) = last.get(n) {
                let step = (at.x - before.x).abs().max((at.y - before.y).abs());
                assert!(step <= 6, "{id:?} went {step} sixteenths in a second");
            }
            visited[n].insert(at.cell());
        }
        last = now;
    }
    assert_eq!(world.hour, hour, "the turn-based clock still waits");
    for (cells, (id, _)) in visited.iter().zip(&watched) {
        assert!(cells.len() > 5, "{id:?} saw only {cells:?}");
    }
}

/// The same time in one piece, by the minute and by the second leaves the
/// world the same, over hours in which people walk to other sites.
#[test]
fn time_in_any_pieces_puts_everyone_in_the_same_place() {
    let mut start = world();
    start.hour = 13;
    let mut whole = start.clone();
    whole.advance(200, AdvanceKind::Spend);
    let mut minutes = start.clone();
    for _ in 0..200 {
        minutes.advance(1, AdvanceKind::Spend);
    }
    assert_eq!(whole.npc_stood, minutes.npc_stood);
    assert!(whole == minutes);
    assert!(!whole.npc_stood.is_empty(), "someone walked over to a site");
    assert_eq!(whole.idle_clock, 200 * 60);

    let mut seconds = start.clone();
    let mut replay = Replay::new(&seconds);
    for _ in 0..90 {
        replay.let_idle(&mut seconds, 1);
    }
    let mut at_once = start;
    at_once.let_idle(90);
    assert!(seconds == at_once);
    assert_eq!(replay.entries.len(), 1, "kept together");
    assert!(replay.replay().unwrap() == seconds);
}

/// People go on from where they stand when their schedule moves them, and
/// from the site's cell once they are there: nobody ever jumps.
#[test]
fn nobody_jumps_when_the_hour_moves_them() {
    let mut world = world();
    world.time_mode = varif_core::TimeMode::RealTime;
    world.hour = 15;
    let place = world.find_place("yhlgrym").unwrap();
    let here = |world: &World| -> Vec<(PersonId, CellPos)> {
        (0..world.people.len() as u32)
            .map(PersonId)
            .filter(|&id| world.current_site(id).is_some_and(|(at, _)| at == place))
            .filter_map(|id| Some((id, world.npc_pos(id)?)))
            .collect()
    };
    let mut walked = BTreeSet::new();
    let mut before = here(&world);
    for _ in 0..75 * 60 {
        world.advance_seconds(1);
        walked.extend(world.npc_walks.keys().copied());
        let now = here(&world);
        for &(id, at) in &now {
            let Some(&(_, was)) = before.iter().find(|(who, _)| *who == id) else {
                continue;
            };
            let step = (at.x - was.x).abs().max((at.y - was.y).abs());
            assert!(step <= 16, "{id:?} jumped {step} sixteenths");
        }
        before = now;
    }
    assert!(!walked.is_empty(), "nobody walked over to another site");
}

#[test]
fn a_merchant_keeps_to_an_open_stall_and_loiters_when_it_is_shut() {
    let mut world = world();
    let trader = person(&world, "stablehand-maphlia-saemis");
    stand_before(&mut world, trader);
    let post = world.party_cell().unwrap();
    let mut cells = |hour| {
        world.hour = hour;
        let mut cells = BTreeSet::new();
        for _ in 0..40 {
            world.let_idle(BOUT_SECONDS as u32 / 2);
            cells.insert(world.npc_cell(trader).unwrap());
        }
        (cells, world.idle_of(trader).map(|i| i.key.as_str()))
    };
    assert_eq!(cells(10), (BTreeSet::from([post]), None));
    let (at_night, idle) = cells(23);
    assert!(at_night.len() > 3, "{at_night:?}");
    assert_eq!(idle, Some("loiter"));
}

/// Whoever the party talks to stands still until it is over, and goes on
/// from there.
#[test]
fn a_talk_holds_the_speaker() {
    let mut world = world();
    let (id, _) = *idlers(&world)
        .iter()
        .find(|&&(id, _)| world.standing(id).is_some_and(|s| s.will_talk()))
        .unwrap();
    stand_before(&mut world, id);
    // Some way into a saunter.
    while !world
        .idle_walk(id)
        .is_some_and(|w| w.walked > 0 && w.walked < w.length())
    {
        world.let_idle(1);
    }
    let cell = world.npc_cell(id).unwrap();
    world.apply(Command::Interact { person: id }).unwrap();
    for _ in 0..5 {
        world.let_idle(BOUT_SECONDS as u32);
        assert_eq!(world.npc_pos(id), Some(CellPos::at_cell(cell)));
    }
    world.conversation = None;
    let mut cells = BTreeSet::new();
    for _ in 0..200 {
        world.let_idle(1);
        cells.insert(world.npc_cell(id).unwrap());
    }
    let first = *cells.iter().find(|&&c| c != cell).unwrap();
    assert!(cells.contains(&cell) && apart(first, cell) <= 2 * LOITER_RADIUS);
}
