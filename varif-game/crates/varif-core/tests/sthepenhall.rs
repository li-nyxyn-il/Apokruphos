//! The residents of Sthepenhall in the real data (plan track J1): their
//! lines, their five-day week, and whom they answer to.

use varif_core::{
    load_world_with, stand_before, Band, Bucket, Command, FactionId, PersonId, RoleId, World,
    HOURS_PER_DAY,
};

mod common;

const RESIDENTS: [&str; 5] = [
    "tharra-jhoryll",
    "pell",
    "haskel",
    "ishvael",
    "mother-wenna",
];
/// The weekdays, as days since Arden.
const ARDEN: u64 = 0;
const BHURDEN: u64 = 1;
const DEREDEN: u64 = 3;
const SELDYN: u64 = 4;
const DAY: u64 = HOURS_PER_DAY as u64;

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    let index = world.people.iter().position(|p| p.key == key);
    PersonId(index.unwrap_or_else(|| panic!("no person {key}")) as u32)
}

/// The site `key` is at on a weekday, at an hour of the day.
fn site_at(world: &World, key: &str, weekday: u64, hour: u64) -> String {
    let schedule = &world.people[person(world, key).index()].schedule;
    let at = schedule.at(weekday * DAY + hour).unwrap();
    let place = world.place(at.place).unwrap();
    assert_eq!(place.key, "sthepenhall", "{key}");
    place.sites[at.site.unwrap().index()].key.clone()
}

/// Every reply on the approved design page, by who says it.
#[test]
fn every_line_on_the_design_page_is_in_the_data() {
    use Band::{Average, High, Low};
    let pages: [(&str, [(Band, &str); 4]); 5] = [
        ("tharra-jhoryll", [
            (Low, "The seat has no business with travelers. The inn is by the gate."),
            (Average, "My husband serves the crown in the north, and I keep his house. Most days, that means I keep his city."),
            (Average, "Every Line in the south is asking who to bend the knee to. I'd like to know what the Audsen offer before I answer."),
            (High, "Sit with us on Seldyn. A city that eats together doesn't turn on itself. That's what my grandmother said, and she held this seat through two sieges."),
        ]),
        ("pell", [
            (Low, "Kitchen's closed to anyone without a seat at the table."),
            (Average, "Every guest the Jhoryll feed goes in my book: name, day, where they came from. Generations of it on those shelves."),
            (Average, "Salt from the Mouth's gone to two copper a measure. The Yhlmahni say the river's low. I say they're counting heads."),
            (High, "Bring me venison and I'll put your name in the book where the Hylvisi will read it. That's worth more in this city than coin."),
        ]),
        ("haskel", [
            (Low, "Toll's a copper a head for walking the docks. Pay or walk elsewhere."),
            (Average, "Down the river go timber, ore and men from the mountains. Up it come salt and pepper. I tax both ways and sleep fine."),
            (Average, "Bandits on the Ypsus road have doubled since the war. Travel in daylight or travel in company."),
            (High, "If you're going north through the falls, take a Yhlgori speaker. Past the lake, nobody answers in Maphlian."),
        ]),
        ("ishvael", [
            (Low, "No sale. Try the Maph stalls; they'll cheat you more politely."),
            (Average, "You Maphs call us the high brought low. We call ourselves the ones who remember what we fell from."),
            (Average, "Salt keeps meat, and silence keeps a trader alive. I'm good with both."),
            (High, "Want to know where the river ends? Ride with me to the Mouth some season. Bring Yhlgori and an empty purse; you'll come back with neither."),
        ]),
        ("mother-wenna", [
            (Low, "Your birds are your own business. Go on."),
            (Average, "Four tonight: the Wall, the Pylgrym, the Lamb, the Flame. A Maph reads that one way, a Yhlgori another. Two coppers and I'll tell you mine."),
            (Average, "When the gulls fly upriver at noon, someone important is about to leave this city."),
            (High, "I'll tell you the reading I don't tell the palace: one day this whole town walks north and doesn't look back. The birds have shown me that every spring since I was a girl."),
        ]),
    ];
    let world = world();
    for (key, lines) in pages {
        let said = &world.people[person(&world, key).index()].dialogue;
        assert_eq!(said.len(), lines.len(), "{key}");
        for (line, (band, reply)) in said.iter().zip(lines) {
            let bucket = match band {
                High => Bucket::Attitude(High),
                other => Bucket::Friendliness(other),
            };
            assert_eq!((line.bucket, line.reply.as_str()), (bucket, reply), "{key}");
            assert!(!line.text.trim().is_empty(), "{key}: {reply}");
        }
    }
}

/// A new game offers each resident's two average lines, and enough goodwill
/// opens the last one without any change in how their faction feels.
#[test]
fn goodwill_alone_opens_every_residents_last_line() {
    let mut world = world();
    for key in RESIDENTS {
        let id = person(&world, key);
        let own = |world: &World| -> Vec<bool> {
            let open = world.standing(id).unwrap().buckets();
            let lines = &world.people[id.index()].dialogue;
            lines.iter().map(|l| open.contains(&l.bucket)).collect()
        };
        assert_eq!(own(&world), [false, true, true, false], "{key}");
        let sheet = world.people[id.index()].sheet.as_mut().unwrap();
        sheet.role = varif_core::Role::Npc {
            follower: false,
            attitude: 80,
        };
        assert_eq!(own(&world), [false, true, true, true], "{key}");
    }
}

#[test]
fn nobody_is_at_the_market_on_seldyn() {
    let world = world();
    for someone in &world.people {
        for hour in SELDYN * DAY..(SELDYN + 1) * DAY {
            let Some(at) = someone.schedule.at(hour) else {
                continue;
            };
            let place = world.place(at.place).unwrap();
            let site = at.site.map(|s| place.sites[s.index()].key.as_str());
            assert!(
                place.key != "sthepenhall" || site != Some("market"),
                "{} is at the market on Seldyn",
                someone.key
            );
        }
    }
}

#[test]
fn the_week_runs_as_the_design_page_has_it() {
    let world = world();
    for key in RESIDENTS {
        let schedule = &world.people[person(&world, key).index()].schedule;
        assert_eq!(schedule.cycle_hours(), 5 * DAY, "{key}");
    }
    for (key, weekday, hour, site) in [
        ("tharra-jhoryll", ARDEN, 9, "palace"),
        ("tharra-jhoryll", ARDEN, 14, "market"),
        ("tharra-jhoryll", ARDEN, 17, "palace"),
        ("tharra-jhoryll", BHURDEN, 15, "palace"),
        ("tharra-jhoryll", DEREDEN, 16, "market"),
        ("tharra-jhoryll", SELDYN, 19, "palace"),
        ("pell", ARDEN, 5, "market"),
        ("pell", BHURDEN, 5, "palace"),
        ("pell", DEREDEN, 7, "market"),
        ("pell", DEREDEN, 20, "inn"),
        ("pell", SELDYN, 20, "palace"),
        ("haskel", ARDEN, 4, "gate"),
        ("haskel", ARDEN, 12, "market"),
        ("haskel", ARDEN, 13, "gate"),
        ("haskel", ARDEN, 15, "market"),
        ("haskel", BHURDEN, 15, "gate"),
        ("haskel", DEREDEN, 18, "market"),
        ("haskel", SELDYN, 9, "gate"),
        ("haskel", SELDYN, 19, "inn"),
        ("ishvael", ARDEN, 3, "inn"),
        ("ishvael", ARDEN, 6, "market"),
        ("ishvael", ARDEN, 18, "inn"),
        ("ishvael", BHURDEN, 0, "dock"),
        ("ishvael", DEREDEN, 17, "market"),
        ("ishvael", SELDYN, 12, "dock"),
        ("mother-wenna", ARDEN, 2, "gate"),
        ("mother-wenna", ARDEN, 9, "market"),
        ("mother-wenna", ARDEN, 11, "gate"),
        ("mother-wenna", SELDYN, 10, "gate"),
    ] {
        let found = site_at(&world, key, weekday, hour);
        assert_eq!(found, site, "{key}, day {weekday}, hour {hour}");
    }
}

/// The week in the schedules starts on Arden, as the calendar's does.
#[test]
fn market_day_in_the_schedules_is_market_day_on_the_calendar() {
    let mut world = world();
    let tharra = person(&world, "tharra-jhoryll");
    let mut at_market = Vec::new();
    for _ in 0..5 {
        world.hour = 15;
        let at = world.whereabouts(tharra).unwrap();
        let place = world.place(at.place).unwrap();
        if place.sites[at.site.unwrap().index()].key == "market" {
            at_market.push(world.date.weekday_name());
        }
        world.date = world.date.next_day();
    }
    at_market.sort_unstable();
    assert_eq!(at_market, ["Arden", "Dereden"]);
}

/// Edmynd stays head of the Line. Haskel serves it without being of it.
#[test]
fn the_seat_is_the_jhorylls() {
    let world = world();
    let line = FactionId::new("line-jhoryll");
    let edmynd = person(&world, "edmynd-jhoryll");
    assert_eq!(world.holders(&line, &RoleId::new("patron")), [edmynd]);
    let haskel = person(&world, "haskel");
    let sheet = world.people[haskel.index()].sheet.as_ref().unwrap();
    assert_eq!(sheet.primary, line);
    assert_eq!(world.roles_of(haskel, &line), [RoleId::new("retainer")]);
}

/// Each can be found and spoken to wherever the week puts them.
#[test]
fn the_residents_can_be_talked_to_at_any_hour() {
    let mut world = world();
    for _ in 0..5 {
        for hour in 0..HOURS_PER_DAY {
            world.hour = hour;
            for key in RESIDENTS {
                let id = person(&world, key);
                stand_before(&mut world, id);
                world
                    .apply(Command::Interact { person: id })
                    .unwrap_or_else(|e| panic!("{key} at {hour}: {e:?}"));
                assert!(!world.dialogue_options(id).is_empty(), "{key}");
            }
        }
        world.date = world.date.next_day();
    }
}
