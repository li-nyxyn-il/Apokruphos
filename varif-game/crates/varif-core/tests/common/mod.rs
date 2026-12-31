//! The real world data, joined from the files in `data/world` at compile time,
//! for the tests that play it.

#[allow(dead_code)]
pub mod own_quest;

/// Small made-up towns in place of `data/world/towns.ron`, so that a test of
/// the rules is quick and does not change when a real town is repainted. The
/// real ones are tested in `real_towns.rs`.
pub const FIRST_LEG: &str = varif_core::world_text!(
    include_str!("../../../../data/world/start.ron"),
    include_str!("../../../../data/world/regions.ron"),
    include_str!("../../../../data/world/places.ron"),
    include_str!("../../../../data/world/roads.ron"),
    include_str!("../../../../data/world/cast.ron"),
    include_str!("../../../../data/world/dialogue.ron"),
    include_str!("../fixtures/small_towns.ron"),
    include_str!("../../../../data/world/water.ron"),
);

/// Where the road from `from` to `to` goes on in `text`, just after its `to`
/// field, however that road is laid out: on one line, or a field to a line
/// as a road with notes is.
#[allow(dead_code)]
pub fn after_road(text: &str, (from, to): (&str, &str)) -> usize {
    let from_field = format!("from: \"{from}\",");
    let to_field = format!("to: \"{to}\",");
    let mut search = 0;
    while let Some(found) = text[search..].find(&from_field) {
        let after_from = search + found + from_field.len();
        let rest = &text[after_from..];
        let gap = rest.len() - rest.trim_start().len();
        if rest[gap..].starts_with(&to_field) {
            return after_from + gap + to_field.len();
        }
        search = after_from;
    }
    panic!("the data has no road from {from} to {to}");
}

/// `text` with `crossings` (RON list items) added to the road from `from` to
/// `to`.
#[allow(dead_code)]
pub fn with_crossings(text: &str, road: (&str, &str), crossings: &str) -> String {
    let at = after_road(text, road);
    format!("{} crossings: [{crossings}],{}", &text[..at], &text[at..])
}

/// Takes every road's encounter chance to nothing, for tests of something
/// else that walk the real roads and must not be stopped by a fight.
#[allow(dead_code)]
pub fn without_encounters(world: &mut varif_core::World) {
    for road in &mut world.roads {
        road.encounter_chance = 0;
    }
}

/// The people files of `data/people`, which the factions file's heads name.
#[allow(dead_code)]
pub fn people() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/people");
    varif_core::read_people_dir(&dir).expect("the people folder should be readable")
}

/// Has the party travel in `mode`, with whatever it lacks for that given to
/// it first: a horse for each member, or a wagon here and two oxen.
#[allow(dead_code)]
pub fn travel_by(world: &mut varif_core::World, mode: varif_core::TravelMode) {
    use varif_core::{mob, Animal, AnimalCondition, MobId, Spot, Wagon, HORSE, OX};
    let everyone = (0..world.people.len() as u32).map(varif_core::PersonId);
    let party: Vec<_> = everyone
        .filter(|id| world.people[id.index()].in_party)
        .collect();
    let give = |world: &mut varif_core::World, kind: &str, owner| {
        let id = MobId::new(kind);
        world.animals.push(Animal {
            name: format!("Beast {}", world.animals.len()),
            condition: AnimalCondition::fresh(mob(&id).unwrap()),
            mob: id,
            owner,
        });
    };
    match mode {
        varif_core::TravelMode::OnFoot => {}
        varif_core::TravelMode::Horse => {
            for owner in party {
                if !world.party_animals(HORSE).any(|horse| horse.owner == owner) {
                    give(world, HORSE, owner);
                }
            }
        }
        varif_core::TravelMode::Caravan => {
            give(world, OX, party[0]);
            give(world, OX, party[0]);
            let stands: Option<Spot> = Some(world.party_spot());
            world.wagons.push(Wagon {
                stands,
                ..Wagon::default()
            });
        }
    }
    let command = varif_core::Command::SetTravelMode { mode };
    world.apply(command).unwrap();
}

/// Whether the night had all it needed of everything.
#[allow(dead_code)]
pub fn lacked_nothing(night: &varif_core::Night) -> bool {
    [night.food, night.water, night.wood, night.shelter]
        .iter()
        .all(|share| share.is_full())
}
