//! Loading a world from a data file.
//!
//! Data files name places by key ("yhlgrym"), which is pleasant to write by
//! hand. Loading checks the file and turns every key into an ID.

use crate::calendar::{Date, HOURS_PER_DAY};
use crate::character::{Character, SheetError};
use crate::crossing::{Crossing, CrossingData};
use crate::dialogue::{Action, Condition, DialogueTree, Sprite, Topic};
use crate::faction::{
    default_crime_kinds, legacy_factions, CrimeKind, Faction, FactionId, FactionKind, FactionRole,
    Hostility, RoleId, Share, DEFAULT_CHILD_SHARE, DEFAULT_PARENT_SHARE, MAX_HOSTILITY,
    MIN_HOSTILITY,
};
use crate::fatigue::Activity;
use crate::ids::{PersonId, PlaceId, SiteId};
use crate::knowledge::{Knowledge, PlayerKnowledge};
use crate::npc::DialogueLine;
use crate::region::{legacy_regions, Region};
use crate::rng::Rng;
use crate::schedule::{RoadLeg, Schedule, Span, Whereabouts};
use crate::sky::Sky;
use crate::space::{MAP_HEIGHT, MAP_WIDTH};
use crate::town::{check_town, CellPos, TownGrid};
use crate::units::{Distance, GameMinutes, TravelMode};
use crate::world::{Person, Place, Road, SiteKind, TimeMode, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

mod checks;
mod error;
mod factions;
mod people;

pub use checks::*;
pub use error::*;
pub use factions::*;
pub use people::*;

/// The world data file as it is written (joined from `data/world`): the start, the
/// places and their sites, the roads, the cast and the general dialogue, with
/// everything named by key. This is the type an editor reads and writes; see
/// [`parse_world_file`], [`check_world_file`] and [`world_file_text`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldFile {
    pub start: StartData,
    pub places: Vec<Place>,
    #[serde(default)]
    pub roads: Vec<RoadData>,
    #[serde(default)]
    pub people: Vec<PersonFile>,
    #[serde(default)]
    pub dialogue: Vec<DialogueLine>,
    /// The regions places may name. A file with none gets the four Pynumbra.
    #[serde(default = "legacy_regions")]
    pub regions: Vec<Region>,
    /// The walkable maps of places with sites, one per place at most.
    #[serde(default)]
    pub towns: Vec<TownGrid>,
}

/// Where and when a new game starts, as the world file writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartData {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    /// Hour of the day, 0 to 23. Omitted files start at hour 0.
    #[serde(default)]
    pub hour: u32,
    pub seed: u64,
    /// The key of the place the party starts in.
    pub party_at: String,
}

/// One road as the world file writes it, with its ends named by place key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadData {
    pub from: String,
    pub to: String,
    /// The length, written in leagues: a whole number (`leagues: 3`) or a
    /// decimal (`leagues: 0.5`), read to the nearest walk-minute.
    #[serde(with = "crate::units::leagues_text")]
    pub leagues: Distance,
    #[serde(default)]
    pub encounter_chance: u32,
    /// The crossings on this road, if any ([`crate::crossing`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crossings: Vec<CrossingData>,
    /// The author's notes on the road: how it was measured, what is
    /// guessed. The editor shows and keeps them; the rules never read them.
    /// Written only when there are any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The road's line on the strategic map, in map cells (pixels of the
    /// 2770 x 2316 map), from `from` to `to`; each point is its map cell's
    /// centre ([`crate::road_shape`]). Only the road's shape: its length in
    /// the rules is still `leagues`. Empty when the road has no shape yet;
    /// otherwise at least two points, all on the map. Written only when
    /// there is one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shape: Vec<(i32, i32)>,
}

/// Refuses a road shape with a single point or a point off the map.
fn check_road_shape(road: &RoadData) -> Result<(), DataError> {
    let bad = |problem: String| DataError::BadRoadShape {
        from: road.from.clone(),
        to: road.to.clone(),
        problem,
    };
    if road.shape.len() == 1 {
        return Err(bad(
            "has a single point; a shape needs at least two".to_string()
        ));
    }
    let on_map = |&(x, y): &(i32, i32)| {
        (0..MAP_WIDTH as i32).contains(&x) && (0..MAP_HEIGHT as i32).contains(&y)
    };
    if let Some(&(x, y)) = road.shape.iter().find(|p| !on_map(p)) {
        return Err(bad(format!("has the point ({x}, {y}), off the map")));
    }
    Ok(())
}

/// Reads the text of a world file, without checking what it says.
pub fn parse_world_file(text: &str) -> Result<WorldFile, DataError> {
    ron::from_str(text).map_err(|e| DataError::Parse(e.to_string()))
}

/// The text of a world file, in pretty RON. [`parse_world_file`] reads it
/// back to an equal value. RON keeps no comments, so this does not either.
pub fn world_file_text(file: &WorldFile) -> String {
    ron::ser::to_string_pretty(file, ron::ser::PrettyConfig::default())
        .expect("a world file is plain data and always serialises")
}

/// Checks a world file with the text of the factions file (`None` for the
/// four old factions) and any people files, and reports the first problem.
/// It runs the loader's own checks, so a file that passes always loads.
pub fn check_world_file(
    file: &WorldFile,
    factions: Option<&str>,
    people: &[(String, String)],
) -> Result<(), DataError> {
    build_world_file(file.clone(), factions, people).map(|_| ())
}

/// Builds a [`World`] from the text of a data file, with the four old
/// factions.
pub fn load_world(text: &str) -> Result<World, DataError> {
    load_world_with(text, None, &[])
}

/// Builds a [`World`] from the text of a data file and any people files,
/// with the four old factions. See [`load_world_with`].
pub fn load_world_with_people(text: &str, people: &[(String, String)]) -> Result<World, DataError> {
    load_world_with(text, None, people)
}

/// Builds a [`World`] from the text of a data file, the text of the factions
/// file, and any people files. `None` for the factions file gives the four
/// old factions with their old hostility.
///
/// Each people pair is a file name without `.ron` and the text of the file,
/// which holds one [`PersonFile`]. A people file replaces the person with the
/// same key in the main file, keeping their place in the table; a new key is
/// added at the end. A file whose name is not its key, or two files with one
/// key, are refused.
pub fn load_world_with(
    text: &str,
    factions: Option<&str>,
    people: &[(String, String)],
) -> Result<World, DataError> {
    build_world_file(parse_world_file(text)?, factions, people)
}

/// As [`load_world_with`], then loads the quest files (name, text) into
/// the world ([`crate::load_quests`]) and starts those that run from the
/// start.
pub fn load_world_with_quests(
    text: &str,
    factions: Option<&str>,
    people: &[(String, String)],
    quests: &[(String, String)],
) -> Result<World, DataError> {
    let mut world = load_world_with(text, factions, people)?;
    crate::quest_data::load_quests(&mut world, quests)?;
    Ok(world)
}

/// The one path from a parsed world file to a [`World`], shared by the
/// loader and [`check_world_file`] so that the two cannot disagree. People
/// files are merged in as [`load_world_with`] describes.
fn build_world_file(
    mut data: WorldFile,
    factions: Option<&str>,
    people: &[(String, String)],
) -> Result<World, DataError> {
    let table = match factions {
        Some(text) => parse_factions(text)?,
        None => FactionTable::legacy(),
    };
    let mut from_files: BTreeSet<String> = BTreeSet::new();
    for (file, file_text) in people {
        let person: PersonFile = ron::from_str(file_text).map_err(|e| DataError::PeopleFile {
            file: file.clone(),
            error: Box::new(DataError::Parse(e.to_string())),
        })?;
        if &person.key != file {
            return Err(DataError::FileKeyMismatch {
                file: file.clone(),
                key: person.key,
            });
        }
        if !from_files.insert(person.key.clone()) {
            return Err(DataError::DuplicatePerson(person.key));
        }
        match data.people.iter().position(|p| p.key == person.key) {
            Some(index) => data.people[index] = person,
            None => data.people.push(person),
        }
    }
    build_world(data, table, &from_files)
}

/// Checks the parsed data and turns it into a [`World`]. `from_files` holds
/// the keys of the people who came from people files, so that a problem with
/// one of them names the file.
fn build_world(
    data: WorldFile,
    table: FactionTable,
    from_files: &BTreeSet<String>,
) -> Result<World, DataError> {
    let faction_ids = table.ids();
    // A BTreeMap keeps its keys in order, so nothing here depends on the
    // arbitrary ordering a HashMap would have.
    let mut place_ids: BTreeMap<String, PlaceId> = BTreeMap::new();
    for (index, place) in data.places.iter().enumerate() {
        let id = PlaceId(index as u32);
        if !good_place_key(&place.key) {
            return Err(DataError::BadPlaceKey(place.key.clone()));
        }
        if place_ids.insert(place.key.clone(), id).is_some() {
            return Err(DataError::DuplicatePlace(place.key.clone()));
        }
    }

    // Region keys follow the same rule as faction keys.
    let mut region_keys: BTreeSet<&str> = BTreeSet::new();
    for region in &data.regions {
        let key = region.key.key();
        if !good_faction_key(key) {
            return Err(DataError::BadRegionKey(key.to_string()));
        }
        if !region_keys.insert(key) {
            return Err(DataError::DuplicateRegion(key.to_string()));
        }
        if region.name.trim().is_empty() {
            return Err(DataError::BlankRegionName(key.to_string()));
        }
    }
    for place in &data.places {
        if let Some(region) = &place.region {
            if !region_keys.contains(region.key()) {
                return Err(DataError::UnknownRegion {
                    place: place.key.clone(),
                    region: region.key().to_string(),
                });
            }
        }
        if let Some(county) = place.county.as_ref().filter(|_| !table.legacy) {
            match table.factions.iter().find(|f| &f.id == county) {
                None => {
                    return Err(DataError::UnknownFaction {
                        owner: format!("the place {} county", place.key),
                        key: county.key().to_string(),
                    })
                }
                Some(f) if f.kind != FactionKind::County => {
                    return Err(faction_problem(
                        county.key(),
                        format!(
                            "is the county of the place \"{}\" but is not a County",
                            place.key
                        ),
                    ))
                }
                Some(_) => {}
            }
        }
    }
    let lookup = |key: &str, used_by: &str| -> Result<PlaceId, DataError> {
        place_ids
            .get(key)
            .copied()
            .ok_or_else(|| DataError::UnknownPlace {
                key: key.to_string(),
                used_by: used_by.to_string(),
            })
    };

    for place in &data.places {
        if place.sites.is_empty() {
            continue;
        }
        if !place.sites.iter().any(|s| s.kind == SiteKind::Gate) {
            return Err(DataError::NoGate(place.key.clone()));
        }
        for (i, site) in place.sites.iter().enumerate() {
            if !good_place_key(&site.key) {
                return Err(DataError::BadSiteKey {
                    place: place.key.clone(),
                    site: site.key.clone(),
                });
            }
            if place.sites[..i].iter().any(|s| s.key == site.key) {
                return Err(DataError::DuplicateSite {
                    place: place.key.clone(),
                    site: site.key.clone(),
                });
            }
            for faced in &site.faces {
                lookup(faced, &format!("the {} of {}", site.name, place.name))?;
            }
        }
    }

    // Each town grid belongs to one place with sites, and is checked
    // against it. It is put on its place once the world is built.
    let mut grids: Vec<(usize, TownGrid)> = Vec::new();
    for grid in &data.towns {
        let Some(&id) = place_ids.get(&grid.place) else {
            return Err(DataError::TownForUnknownPlace(grid.place.clone()));
        };
        if grids.iter().any(|(index, _)| *index == id.index()) {
            return Err(DataError::DuplicateTown(grid.place.clone()));
        }
        let place = &data.places[id.index()];
        if place.sites.is_empty() {
            return Err(DataError::TownWithoutSites(grid.place.clone()));
        }
        let filled = check_town(grid, place)?;
        grids.push((id.index(), filled));
    }

    let start = &data.start;
    let date = Date::new(start.year, start.month, start.day).ok_or(DataError::BadStartDate {
        year: start.year,
        month: start.month,
        day: start.day,
    })?;
    if start.hour >= HOURS_PER_DAY {
        return Err(DataError::BadStartHour { hour: start.hour });
    }
    let party_at = lookup(&start.party_at, "the start")?;
    let party_site = data.places[party_at.index()].gate_for(None);

    let mut roads: Vec<Road> = Vec::new();
    let mut crossings: Vec<Crossing> = Vec::new();
    for road in &data.roads {
        let a = lookup(&road.from, "a road")?;
        let b = lookup(&road.to, "a road")?;
        if a == b {
            return Err(DataError::RoadToItself(road.from.clone()));
        }
        if road.leagues.is_zero() {
            return Err(DataError::NoLeagues {
                from: road.from.clone(),
                to: road.to.clone(),
            });
        }
        if road.encounter_chance > 100 {
            return Err(DataError::BadEncounterChance {
                from: road.from.clone(),
                to: road.to.clone(),
                chance: road.encounter_chance,
            });
        }
        if roads.iter().any(|r| r.joins(a, b)) {
            return Err(DataError::DuplicateRoad {
                from: road.from.clone(),
                to: road.to.clone(),
            });
        }
        check_road_shape(road)?;
        roads.push(Road {
            a,
            b,
            length: road.leagues,
            encounter_chance: road.encounter_chance,
        });
        for crossing in &road.crossings {
            let built = build_crossing(crossing, road, (a, b), &crossings, &faction_ids)?;
            crossings.push(built);
        }
    }

    let blank = |lines: &[DialogueLine]| lines.iter().any(|l| l.text.trim().is_empty());
    if blank(&data.dialogue) {
        return Err(DataError::BlankDialogue {
            owner: "the general dialogue".to_string(),
        });
    }

    let mut seen_player = false;
    let mut build = |mut person: PersonFile| -> Result<Person, DataError> {
        // People in the party start wherever the party starts.
        let at = if person.in_party {
            party_at
        } else {
            lookup(&person.at, &person.name)?
        };
        if let Some(sheet) = &mut person.sheet {
            sheet.adopt_player_faction();
            sheet.check().map_err(|error| DataError::BadSheet {
                person: person.name.clone(),
                error,
            })?;
            for faction in std::iter::once(&sheet.primary).chain(&sheet.secondary) {
                if !faction_ids.contains(faction) {
                    return Err(DataError::UnknownFaction {
                        owner: person.key.clone(),
                        key: faction.key().to_string(),
                    });
                }
            }
            if sheet.role.is_player() {
                if seen_player {
                    return Err(DataError::TwoPlayers);
                }
                seen_player = true;
            }
        }
        if blank(&person.dialogue) {
            return Err(DataError::BlankDialogue {
                owner: format!("{}'s dialogue", person.name),
            });
        }
        let schedule = load_schedule(
            &person.name,
            &person.schedule,
            &data.places,
            &roads,
            &lookup,
        )?;
        let place = &data.places[at.index()];
        let site = match person.site.as_deref() {
            Some(key) => Some(place.find_site(key).ok_or_else(|| DataError::UnknownSite {
                person: person.name.clone(),
                place: place.name.clone(),
                site: key.to_string(),
            })?),
            None if !person.in_party && !place.sites.is_empty() => {
                return Err(DataError::MissingSite {
                    person: person.name.clone(),
                    place: place.name.clone(),
                });
            }
            None => None,
        };
        for (i, sprite) in person.sprites.iter().enumerate() {
            if person.sprites[..i].iter().any(|s| s.name == sprite.name) {
                return Err(DataError::DuplicateSprite {
                    person: person.key.clone(),
                    sprite: sprite.name.clone(),
                });
            }
        }
        let sites: Vec<String> = place.sites.iter().map(|s| s.key.clone()).collect();
        let own_nodes = person.tree.as_ref().map_or(&[][..], |t| &t.nodes[..]);
        check_topics(&person.topics, own_nodes, &sites, &faction_ids).map_err(|problem| {
            DataError::BadTree {
                person: person.key.clone(),
                problem,
            }
        })?;
        if let Some(tree) = &person.tree {
            check_tree(tree, &person.sprites, &sites, &faction_ids).map_err(
                |problem| match problem {
                    TreeProblem::UnknownFaction(key) => DataError::UnknownFaction {
                        owner: format!("{}'s dialogue", person.name),
                        key,
                    },
                    problem => DataError::BadTree {
                        person: person.key.clone(),
                        problem,
                    },
                },
            )?;
        }
        Ok(Person {
            key: person.key,
            name: person.name,
            title: person.title,
            at,
            in_party: person.in_party,
            recruitable: person.recruitable,
            sheet: person.sheet,
            dialogue: person.dialogue,
            site,
            schedule,
            tree: person.tree,
            sprites: person.sprites,
            dismissed: false,
            before_joining: None,
            stay: None,
            homeward: None,
            travel_mode: person.travel_mode,
            dead: false,
            topics: person.topics,
        })
    };

    let mut people: Vec<Person> = Vec::new();
    for person in data.people {
        if people.iter().any(|p| p.key == person.key) {
            return Err(DataError::DuplicatePerson(person.key));
        }
        let key = person.key.clone();
        let built = build(person).map_err(|error| {
            if from_files.contains(&key) {
                DataError::PeopleFile {
                    file: key,
                    error: Box::new(error),
                }
            } else {
                error
            }
        });
        people.push(built?);
    }

    let mut heads = BTreeMap::new();
    let mut role_holders: BTreeMap<FactionId, BTreeMap<RoleId, Vec<PersonId>>> = BTreeMap::new();
    for (faction, role, key) in &table.holders {
        let is_head = table
            .factions
            .iter()
            .find(|f| &f.id == faction)
            .is_some_and(|f| &f.head_role() == role);
        let Some(index) = people.iter().position(|p| &p.key == key) else {
            return Err(if is_head {
                DataError::UnknownHead {
                    faction: faction.key().to_string(),
                    person: key.clone(),
                }
            } else {
                faction_problem(
                    faction.key(),
                    format!(
                        "the holder of \"{}\" is \"{key}\", who is not in the world",
                        role.key()
                    ),
                )
            });
        };
        if !people[index]
            .sheet
            .as_ref()
            .is_some_and(|sheet| sheet.belongs_to(faction))
        {
            return Err(if is_head {
                DataError::HeadNotMember {
                    faction: faction.key().to_string(),
                    person: key.clone(),
                }
            } else {
                faction_problem(
                    faction.key(),
                    format!(
                        "the holder of \"{}\" is \"{key}\", who is not a member",
                        role.key()
                    ),
                )
            });
        }
        let id = PersonId(index as u32);
        if is_head {
            heads.insert(faction.clone(), id);
        } else {
            role_holders
                .entry(faction.clone())
                .or_default()
                .entry(role.clone())
                .or_default()
                .push(id);
        }
    }

    let mut places = data.places;
    if table.legacy {
        for place in &mut places {
            place.county = None;
        }
    }
    for (index, grid) in grids {
        places[index].grid = Some(grid);
    }
    let party_pos = party_site
        .and_then(|site| places[party_at.index()].site_cell(site))
        .map(CellPos::at_cell);

    Ok(World {
        date,
        hour: start.hour,
        minute: 0,
        second: 0,
        walked_this_minute: false,
        time_mode: TimeMode::TurnBased,
        time_scale: 1,
        clock_paused: false,
        journey_started: false,
        rng: Rng::new(start.seed),
        game_seed: Some(start.seed),
        next_fight_id: 0,
        fight: None,
        next_mob_uid: 0,
        carcasses: Vec::new(),
        cleared: Default::default(),
        map_positions: BTreeMap::new(),
        road_biomes: BTreeMap::new(),
        field_biomes: None,
        next_carcass_id: 0,
        horses: BTreeMap::new(),
        haunts: Vec::new(),
        next_spirit_id: 0,
        haunt_penalty: 0,
        places,
        roads,
        people,
        party_at,
        party_site,
        party_pos,
        town_walk: None,
        npc_walks: BTreeMap::new(),
        camped: false,
        journal: Vec::new(),
        journey: None,
        off_road: None,
        travel_mode: TravelMode::OnFoot,
        activity: Activity::Idle,
        hostility: table.hostility,
        factions: table.factions,
        regions: data.regions,
        heads,
        role_holders,
        crimes: Vec::new(),
        crime_kinds: table.crime_kinds,
        dialogue: data.dialogue,
        conversation: None,
        conversation_node: None,
        conversation_hub: None,
        quests: Vec::new(),
        quest_states: BTreeMap::new(),
        topics: BTreeMap::new(),
        in_command: false,
        sky: Sky::new(start.seed),
        flags: BTreeSet::new(),
        known: PlayerKnowledge::default(),
        crossings,
        crossing_log: Vec::new(),
        weather_override: None,
    })
}

/// Checks one crossing on `road`, whose ends are `ends`, against the
/// crossings already `built` and the known factions.
fn build_crossing(
    data: &CrossingData,
    road: &RoadData,
    ends: (PlaceId, PlaceId),
    built: &[Crossing],
    factions: &[FactionId],
) -> Result<Crossing, DataError> {
    if data.key.trim().is_empty() {
        return Err(DataError::BlankCrossingKey {
            from: road.from.clone(),
            to: road.to.clone(),
        });
    }
    if built.iter().any(|crossing| crossing.key == data.key) {
        return Err(DataError::DuplicateCrossing(data.key.clone()));
    }
    if data.at > road.leagues {
        return Err(DataError::CrossingPastRoadEnd(data.key.clone()));
    }
    let modes = data
        .modes
        .clone()
        .unwrap_or_else(|| data.kind.default_modes());
    if modes.is_empty() {
        return Err(DataError::NoCrossingModes(data.key.clone()));
    }
    if let Some(controller) = &data.controller {
        if !factions.contains(controller) {
            return Err(DataError::UnknownFaction {
                owner: format!("the crossing {}", data.key),
                key: controller.key().to_string(),
            });
        }
    }
    Ok(Crossing {
        key: data.key.clone(),
        name: data.name.clone(),
        kind: data.kind,
        modes,
        road: ends,
        at: data.at,
        extra: GameMinutes::new(data.extra_minutes),
        toll: data.toll,
        controller: data.controller.clone(),
        state: data.state,
        edge: data.edge,
    })
}
