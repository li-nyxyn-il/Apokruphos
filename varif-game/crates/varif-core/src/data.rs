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

/// One person as a data file writes them, with places and sites named by
/// key. This is the type an editor reads and writes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersonFile {
    pub key: String,
    pub name: String,
    pub title: String,
    pub at: String,
    /// The key of a site inside `at`, when that place has sites.
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub in_party: bool,
    #[serde(default)]
    pub recruitable: bool,
    #[serde(default)]
    pub sheet: Option<Character>,
    #[serde(default)]
    pub dialogue: Vec<DialogueLine>,
    #[serde(default)]
    pub schedule: ScheduleData,
    /// A scripted conversation, used in place of `dialogue`.
    #[serde(default)]
    pub tree: Option<DialogueTree>,
    /// The pictures the tree may show.
    #[serde(default)]
    pub sprites: Vec<Sprite>,
    /// How they travel when they choose their own way. On foot when left
    /// out.
    #[serde(default, skip_serializing_if = "crate::world::is_on_foot")]
    pub travel_mode: TravelMode,
    /// Their own topics: lines that appear while attached or while a flag
    /// is set. A quest's lines for them live in the quest's file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<Topic>,
}

/// A schedule as a data file writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleData {
    #[serde(default)]
    pub spans: Vec<SpanData>,
}

/// One span of a schedule as a data file writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanData {
    pub hours: u32,
    pub place: String,
    #[serde(default)]
    pub site: Option<String>,
    /// The place key the NPC is walking from, when the span is travel.
    #[serde(default)]
    pub road_from: Option<String>,
    /// The place key the NPC is walking toward, when the span is travel.
    #[serde(default)]
    pub road_to: Option<String>,
}

/// What is wrong with a dialogue tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeProblem {
    /// The tree has no entry, so no conversation could open.
    NoEntries,
    /// A crime action names no crime kind.
    BlankCrimeKind,
    /// Two nodes share this key.
    DuplicateNode(String),
    /// An entry or a choice leads to a node that is not there.
    MissingNode(String),
    /// An hour that is not from 0 to 23.
    BadHour(u32),
    /// `PartyAtSite` names a site the person's place does not have.
    UnknownSite(String),
    /// A flag with no name.
    BlankFlag,
    /// A node shows a sprite the person does not have.
    UnknownSprite(String),
    /// A journal entry with no text, which the game refuses to write.
    BlankJournal,
    /// A hostility change from a faction toward itself, which the game
    /// refuses.
    HostilityTowardItself(FactionId),
    /// A given or taken item with no name.
    BlankItemName,
    /// An item to grant that could not be carried, with the reason.
    BadGrantedItem(String),
    /// A condition or action names a faction that is not in the factions
    /// file.
    UnknownFaction(String),
    /// A reveal or a knowledge condition the game would refuse, with the
    /// reason.
    BadKnowledge(String),
    /// Something that needs a key or a name has a blank one: a quest, a
    /// stage, a topic, a person.
    Blank(&'static str),
    /// A node key with a `/` (kept for quest nodes) or the reserved `<back>`.
    ReservedNodeKey(String),
    /// Two topics share this key.
    DuplicateTopic(String),
}

impl fmt::Display for TreeProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TreeProblem::NoEntries => write!(f, "the tree has no entry"),
            TreeProblem::DuplicateNode(key) => write!(f, "two nodes share the key \"{key}\""),
            TreeProblem::MissingNode(key) => write!(f, "nothing is called \"{key}\" in the tree"),
            TreeProblem::BadHour(hour) => write!(f, "the hour {hour} is not from 0 to 23"),
            TreeProblem::UnknownSite(key) => write!(f, "the place has no site \"{key}\""),
            TreeProblem::BlankFlag => write!(f, "a flag has no name"),
            TreeProblem::BadKnowledge(reason) => write!(f, "{reason}"),
            TreeProblem::UnknownSprite(name) => write!(f, "there is no sprite \"{name}\""),
            TreeProblem::BlankJournal => write!(f, "a journal entry has no text"),
            TreeProblem::BlankCrimeKind => write!(f, "a crime action names no crime kind"),
            TreeProblem::HostilityTowardItself(faction) => write!(
                f,
                "a hostility change is from {} toward itself",
                faction.key()
            ),
            TreeProblem::BlankItemName => write!(f, "an item to give or take has no name"),
            TreeProblem::BadGrantedItem(reason) => {
                write!(f, "an item to grant cannot be carried: {reason}")
            }
            TreeProblem::UnknownFaction(key) => write!(f, "there is no faction \"{key}\""),
            TreeProblem::Blank(what) => write!(f, "{what} is blank"),
            TreeProblem::ReservedNodeKey(key) => write!(
                f,
                "the node key \"{key}\" may not hold a / or be \"{}\"",
                crate::quest::BACK
            ),
            TreeProblem::DuplicateTopic(key) => write!(f, "two topics share the key \"{key}\""),
        }
    }
}

/// What is wrong with a data file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataError {
    Parse(String),
    BadStartDate {
        year: u32,
        month: u32,
        day: u32,
    },
    /// The start hour was not from 0 to 23.
    BadStartHour {
        hour: u32,
    },
    DuplicatePlace(String),
    DuplicatePerson(String),
    UnknownPlace {
        key: String,
        used_by: String,
    },
    RoadToItself(String),
    DuplicateRoad {
        from: String,
        to: String,
    },
    /// A road's shape has a single point, or a point off the map.
    BadRoadShape {
        from: String,
        to: String,
        problem: String,
    },
    DuplicateSite {
        place: String,
        site: String,
    },
    NoGate(String),
    BadSheet {
        person: String,
        error: SheetError,
    },
    TwoPlayers,
    /// A dialogue line has no words for the player to say. `owner` is the
    /// person it belongs to, or "the general dialogue".
    BlankDialogue {
        owner: String,
    },
    /// A person names a site that their place does not have.
    UnknownSite {
        person: String,
        place: String,
        site: String,
    },
    /// A person in a place with sites was not given one. Followers are
    /// excused: they travel with the party.
    MissingSite {
        person: String,
        place: String,
    },
    /// A schedule span lasts no hours.
    EmptySpan {
        person: String,
    },
    /// A travel span named one end of the road and not the other.
    RoadNeedsTwoEnds {
        person: String,
    },
    /// A person's dialogue tree is not sound.
    BadTree {
        person: String,
        problem: TreeProblem,
    },
    /// Two of a person's sprites share a name.
    DuplicateSprite {
        person: String,
        sprite: String,
    },
    /// A quest file could not be loaded. `file` is its name without
    /// `.ron`, and `problem` says what was wrong inside it.
    QuestFile {
        file: String,
        problem: String,
    },
    /// A people file could not be loaded. `file` is its name without
    /// `.ron`, and `error` is what was wrong inside it.
    PeopleFile {
        file: String,
        error: Box<DataError>,
    },
    /// A people file's name is not the key of the person inside it.
    FileKeyMismatch {
        file: String,
        key: String,
    },
    /// The person has no character sheet, so there is no one to talk to.
    NoSheet(String),
    /// The factions file could not be read.
    FactionsParse(String),
    /// Two factions share this key.
    DuplicateFaction(String),
    /// A faction key that is empty or holds anything but lower-case
    /// letters, digits, `_` and `-`.
    BadFactionKey(String),
    /// A faction with no name. The value is its key.
    BlankFactionName(String),
    /// The factions file has no `player` faction.
    NoPlayerFaction,
    /// The `player` faction is marked joinable.
    PlayerJoinable,
    /// A faction key that is not in the factions file. `owner` says where
    /// it was found: a person key, "<faction> hostility", or
    /// "<person>'s dialogue".
    UnknownFaction {
        owner: String,
        key: String,
    },
    /// A hostility index outside 0 to 100.
    HostilityOutOfRange {
        from: String,
        toward: String,
        index: u32,
    },
    /// A faction's head is not a person in the world.
    UnknownHead {
        faction: String,
        person: String,
    },
    /// A faction's head does not belong to that faction.
    HeadNotMember {
        faction: String,
        person: String,
    },
    /// Something in a faction's hierarchy, roles, holders or the crime
    /// kinds that cannot be: `problem` says what.
    FactionProblem {
        faction: String,
        problem: String,
    },
    /// Two regions share this key.
    DuplicateRegion(String),
    /// A region key that is empty or holds anything but lower-case letters,
    /// digits, `_` and `-`.
    BadRegionKey(String),
    /// A region with no name. The value is its key.
    BlankRegionName(String),
    /// A place names a region that is not in the world's list.
    UnknownRegion {
        place: String,
        region: String,
    },
    /// A road of no leagues.
    NoLeagues {
        from: String,
        to: String,
    },
    /// A crossing with a blank key, on the road between `from` and `to`.
    BlankCrossingKey {
        from: String,
        to: String,
    },
    /// Two crossings share this key.
    DuplicateCrossing(String),
    /// A crossing further along its road than the road is long.
    CrossingPastRoadEnd(String),
    /// A crossing that lists no modes, so nothing could ever cross it.
    NoCrossingModes(String),
    /// A road whose encounter chance is over 100.
    BadEncounterChance {
        from: String,
        to: String,
        chance: u32,
    },
    /// A place key that is empty or holds anything but lower-case letters,
    /// digits and `-`.
    BadPlaceKey(String),
    /// A site key that breaks the same rule as place keys.
    BadSiteKey {
        place: String,
        site: String,
    },
    /// A travel span walks between two places that no road joins.
    NoRoadForLeg {
        person: String,
        from: String,
        to: String,
    },
    /// A travel span's place is not the end of the road it walks toward.
    LegNotToPlace {
        person: String,
    },
    /// A span names a site and a road at once: someone on the road is at
    /// no site.
    SiteOnTheRoad {
        person: String,
    },
    /// The map layout file could not be read.
    LayoutParse(String),
    /// A town grid names a place that is not in the file.
    TownForUnknownPlace(String),
    /// Two town grids for one place.
    DuplicateTown(String),
    /// A town grid for a place with no sites, so nothing to walk between.
    TownWithoutSites(String),
    /// A town grid's layers are not one rectangle of the same size.
    BadTownShape {
        place: String,
        problem: String,
    },
    /// A town grid cell holds a character its layer does not use.
    BadTownCell {
        place: String,
        layer: String,
        x: u32,
        y: u32,
        found: char,
    },
    /// A site of the place has no cell on its town grid.
    UnplacedSite {
        place: String,
        site: String,
    },
    /// A town grid places a site the place does not have.
    UnknownTownSite {
        place: String,
        site: String,
    },
    /// A site's cell is off the town grid.
    SiteOffGrid {
        place: String,
        site: String,
    },
    /// A site stands on a cell no one can stand on.
    SiteNotWalkable {
        place: String,
        site: String,
    },
    /// No walk from a gate reaches a site.
    SiteUnreachable {
        place: String,
        site: String,
    },
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataError::Parse(message) => write!(f, "the file could not be read: {message}"),
            DataError::BadStartDate { year, month, day } => {
                write!(f, "the start date {day}/{month}/{year} is not a real date")
            }
            DataError::BadStartHour { hour } => {
                write!(f, "the start hour {hour} is not from 0 to 23")
            }
            DataError::DuplicatePlace(key) => write!(f, "two places share the key \"{key}\""),
            DataError::DuplicatePerson(key) => write!(f, "two people share the key \"{key}\""),
            DataError::UnknownPlace { key, used_by } => {
                write!(
                    f,
                    "{used_by} names a place \"{key}\" that is not in the file"
                )
            }
            DataError::RoadToItself(key) => write!(f, "a road joins \"{key}\" to itself"),
            DataError::DuplicateRoad { from, to } => {
                write!(f, "there are two roads between \"{from}\" and \"{to}\"")
            }
            DataError::BadRoadShape { from, to, problem } => write!(
                f,
                "the shape of the road from \"{from}\" to \"{to}\" {problem}"
            ),
            DataError::DuplicateSite { place, site } => {
                write!(f, "two sites in \"{place}\" share the key \"{site}\"")
            }
            DataError::NoGate(place) => {
                write!(f, "\"{place}\" has sites but no gate to come in by")
            }
            DataError::BadSheet { person, error } => {
                write!(f, "{person}'s sheet is not valid: {error}")
            }
            DataError::TwoPlayers => write!(f, "two people are the player"),
            DataError::BlankDialogue { owner } => {
                write!(f, "a line in {owner} has nothing to say")
            }
            DataError::UnknownSite {
                person,
                place,
                site,
            } => write!(f, "{person} names a site \"{site}\" that is not in {place}"),
            DataError::MissingSite { person, place } => {
                write!(f, "{person} is in {place} but names no site")
            }
            DataError::EmptySpan { person } => {
                write!(f, "a span in {person}'s schedule lasts no hours")
            }
            DataError::RoadNeedsTwoEnds { person } => {
                write!(
                    f,
                    "a travel span in {person}'s schedule names one end of the road and not the other"
                )
            }
            DataError::BadTree { person, problem } => {
                write!(f, "{person}'s dialogue tree is not valid: {problem}")
            }
            DataError::DuplicateSprite { person, sprite } => {
                write!(f, "{person} has two sprites named \"{sprite}\"")
            }
            DataError::QuestFile { file, problem } => {
                write!(f, "the quest file \"{file}.ron\": {problem}")
            }
            DataError::PeopleFile { file, error } => {
                write!(f, "the people file \"{file}.ron\": {error}")
            }
            DataError::FileKeyMismatch { file, key } => {
                write!(
                    f,
                    "the people file \"{file}.ron\" holds the person \"{key}\"; the file must be named \"{key}.ron\""
                )
            }
            DataError::NoSheet(key) => write!(f, "{key} has no character sheet"),
            DataError::FactionsParse(message) => {
                write!(f, "the factions file could not be read: {message}")
            }
            DataError::DuplicateFaction(key) => {
                write!(f, "two factions share the key \"{key}\"")
            }
            DataError::BadFactionKey(key) => write!(
                f,
                "the faction key \"{key}\" is not valid: use lower-case letters, digits, _ and -"
            ),
            DataError::BlankFactionName(key) => write!(f, "the faction \"{key}\" has no name"),
            DataError::NoPlayerFaction => {
                write!(f, "the factions file has no \"player\" faction")
            }
            DataError::PlayerJoinable => write!(f, "the \"player\" faction cannot be joinable"),
            DataError::UnknownFaction { owner, key } => write!(
                f,
                "{owner} names a faction \"{key}\" that is not in the factions file"
            ),
            DataError::HostilityOutOfRange {
                from,
                toward,
                index,
            } => write!(
                f,
                "the hostility of \"{from}\" toward \"{toward}\" is {index}, not from 0 to 100"
            ),
            DataError::UnknownHead { faction, person } => write!(
                f,
                "the head of \"{faction}\" is \"{person}\", who is not in the world"
            ),
            DataError::HeadNotMember { faction, person } => write!(
                f,
                "the head of \"{faction}\" is \"{person}\", who is not a member"
            ),
            DataError::FactionProblem { faction, problem } => {
                write!(f, "the faction \"{faction}\": {problem}")
            }
            DataError::DuplicateRegion(key) => write!(f, "two regions share the key \"{key}\""),
            DataError::BadRegionKey(key) => write!(
                f,
                "the region key \"{key}\" is not valid: use lower-case letters, digits, _ and -"
            ),
            DataError::BlankRegionName(key) => write!(f, "the region \"{key}\" has no name"),
            DataError::UnknownRegion { place, region } => write!(
                f,
                "\"{place}\" is in a region \"{region}\" that is not in the list of regions"
            ),
            DataError::BlankCrossingKey { from, to } => write!(
                f,
                "a crossing on the road between \"{from}\" and \"{to}\" has no key"
            ),
            DataError::DuplicateCrossing(key) => {
                write!(f, "two crossings share the key \"{key}\"")
            }
            DataError::CrossingPastRoadEnd(key) => {
                write!(f, "the crossing \"{key}\" is further along than its road is long")
            }
            DataError::NoCrossingModes(key) => {
                write!(f, "the crossing \"{key}\" lists no travel modes")
            }
            DataError::NoLeagues { from, to } => {
                write!(
                    f,
                    "the road between \"{from}\" and \"{to}\" must be longer than 0 leagues"
                )
            }
            DataError::BadEncounterChance { from, to, chance } => write!(
                f,
                "the road between \"{from}\" and \"{to}\" has an encounter chance of {chance}, over 100"
            ),
            DataError::BadPlaceKey(key) => write!(
                f,
                "the place key \"{key}\" is not valid: use lower-case letters, digits and -"
            ),
            DataError::BadSiteKey { place, site } => write!(
                f,
                "the site key \"{site}\" in \"{place}\" is not valid: use lower-case letters, digits and -"
            ),
            DataError::NoRoadForLeg { person, from, to } => write!(
                f,
                "a travel span in {person}'s schedule walks from \"{from}\" to \"{to}\", but no road joins them"
            ),
            DataError::LegNotToPlace { person } => write!(
                f,
                "a travel span in {person}'s schedule is not in the place its road leads to"
            ),
            DataError::SiteOnTheRoad { person } => write!(
                f,
                "a span in {person}'s schedule names both a site and a road: someone on the road is at no site"
            ),
            DataError::LayoutParse(message) => {
                write!(f, "the map layout file could not be read: {message}")
            }
            DataError::TownForUnknownPlace(key) => {
                write!(f, "a town grid names a place \"{key}\" that is not in the file")
            }
            DataError::DuplicateTown(key) => write!(f, "\"{key}\" has two town grids"),
            DataError::TownWithoutSites(key) => {
                write!(f, "\"{key}\" has a town grid but no sites")
            }
            DataError::BadTownShape { place, problem } => {
                write!(f, "the town grid of \"{place}\" is not one rectangle: {problem}")
            }
            DataError::BadTownCell {
                place,
                layer,
                x,
                y,
                found,
            } => write!(
                f,
                "the {layer} layer of \"{place}\" has {found:?} at ({x}, {y}), which it does not use"
            ),
            DataError::UnplacedSite { place, site } => {
                write!(f, "the site \"{site}\" has no cell on the town grid of \"{place}\"")
            }
            DataError::UnknownTownSite { place, site } => write!(
                f,
                "the town grid of \"{place}\" places a site \"{site}\" the place does not have"
            ),
            DataError::SiteOffGrid { place, site } => {
                write!(f, "the site \"{site}\" is off the town grid of \"{place}\"")
            }
            DataError::SiteNotWalkable { place, site } => write!(
                f,
                "the site \"{site}\" in \"{place}\" stands on a cell no one can stand on"
            ),
            DataError::SiteUnreachable { place, site } => write!(
                f,
                "no walk from a gate of \"{place}\" reaches the site \"{site}\""
            ),
        }
    }
}

impl std::error::Error for DataError {}

/// The factions file as it is written: the table of factions, their heads,
/// and the hostility each holds toward the others. This is the type an
/// editor reads and writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionsFile {
    pub factions: Vec<FactionEntry>,
    /// The hostility of any pair no entry names.
    #[serde(default = "fifty")]
    pub default_hostility: u32,
    /// Roles shared by every faction that names the set, by set name, such
    /// as `county`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub role_sets: BTreeMap<String, Vec<FactionRole>>,
    /// The kinds of crime, with their severity and how fast they fade.
    /// Empty means [`default_crime_kinds`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crime_kinds: Vec<CrimeKind>,
}

/// One faction in the factions file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionEntry {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub joinable: bool,
    /// The key of the person who leads the faction: the holder of its head
    /// role. The same as naming them under `holders`.
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "is_other")]
    pub kind: FactionKind,
    /// The key of the faction this one is a subfaction of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The name of the role set in `role_sets` this faction's roles start
    /// from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_set: Option<String>,
    /// Roles of this faction's own. One with the key of a role from the set
    /// replaces it, so a faction can change a shared role's weight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<FactionRole>,
    /// Who holds each role at the start, by role key, as person keys.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub holders: BTreeMap<String, Vec<String>>,
    /// Percent of its grievance that reaches its parent. `None` for the
    /// default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_share: Option<Share>,
    /// Percent of its own grievance that reaches each child. `None` for the
    /// default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_share: Option<Share>,
    /// Whether the faction is in play at the start.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub active: bool,
    /// Whether its members may yield in a fight. `None` to go by its
    /// parent; yes when no faction above says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surrender: Option<bool>,
    /// What it does with those it beats in a fight. `None` to go by its
    /// parent; [`crate::combat::DefeatTable::default`] when no faction
    /// above says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defeat: Option<crate::combat::DefeatTable>,
    /// This faction's hostility toward each faction named, by key.
    #[serde(default)]
    pub hostility: BTreeMap<String, u32>,
}

impl Default for FactionEntry {
    fn default() -> FactionEntry {
        FactionEntry {
            key: String::new(),
            name: String::new(),
            joinable: false,
            head: None,
            notes: String::new(),
            kind: FactionKind::Other,
            parent: None,
            role_set: None,
            roles: Vec::new(),
            holders: BTreeMap::new(),
            parent_share: None,
            child_share: None,
            active: true,
            surrender: None,
            defeat: None,
            hostility: BTreeMap::new(),
        }
    }
}

fn is_other(kind: &FactionKind) -> bool {
    *kind == FactionKind::Other
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn fifty() -> u32 {
    50
}

/// Reads the text of a factions file, without checking what it says.
pub fn parse_factions_file(text: &str) -> Result<FactionsFile, DataError> {
    ron::from_str(text).map_err(|e| DataError::FactionsParse(e.to_string()))
}

/// The text of a factions file, in pretty RON. `load_world_with` reads it
/// back unchanged.
pub fn factions_file_text(file: &FactionsFile) -> String {
    ron::ser::to_string_pretty(file, ron::ser::PrettyConfig::default())
        .expect("a factions file is plain data and always serialises")
}

/// Reads `factions.ron` from the folder of `data_file`. `None` when the
/// file is not there, since the factions file is optional.
pub fn read_factions_file(data_file: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(data_file.with_file_name("factions.ron")) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The factions file once it has been checked.
struct FactionTable {
    factions: Vec<Faction>,
    hostility: Hostility,
    /// Each role held at the start: faction, role, and the person's key.
    /// The head role's holder becomes the faction's head.
    holders: Vec<(FactionId, RoleId, String)>,
    crime_kinds: Vec<CrimeKind>,
    /// True for the four old factions used when there is no factions file,
    /// and for a factions file that names no county (one written before
    /// counties, such as the editor's start from the old factions). A world
    /// built on such a table has no counties, so places' counties are
    /// dropped rather than refused.
    legacy: bool,
}

impl FactionTable {
    fn legacy() -> FactionTable {
        FactionTable {
            factions: legacy_factions(),
            hostility: Hostility::legacy(),
            holders: Vec::new(),
            crime_kinds: default_crime_kinds(),
            legacy: true,
        }
    }

    fn ids(&self) -> Vec<FactionId> {
        self.factions.iter().map(|f| f.id.clone()).collect()
    }
}

/// Place and site keys: lower-case letters, digits and `-`, and not empty.
fn good_place_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn good_faction_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Reads the factions file and checks it by itself: keys, names, the
/// `player` faction, and the hostility entries.
fn parse_factions(text: &str) -> Result<FactionTable, DataError> {
    let file = parse_factions_file(text)?;
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for entry in &file.factions {
        if !good_faction_key(&entry.key) {
            return Err(DataError::BadFactionKey(entry.key.clone()));
        }
        if !keys.insert(&entry.key) {
            return Err(DataError::DuplicateFaction(entry.key.clone()));
        }
        if entry.name.trim().is_empty() {
            return Err(DataError::BlankFactionName(entry.key.clone()));
        }
    }
    match file
        .factions
        .iter()
        .find(|f| f.key == FactionId::PLAYER.key())
    {
        None => return Err(DataError::NoPlayerFaction),
        Some(entry) if entry.joinable => return Err(DataError::PlayerJoinable),
        Some(_) => {}
    }
    if file.default_hostility > MAX_HOSTILITY {
        return Err(DataError::HostilityOutOfRange {
            from: "the default".to_string(),
            toward: "the default".to_string(),
            index: file.default_hostility,
        });
    }
    let mut hostility = Hostility::new(file.default_hostility);
    for entry in &file.factions {
        for (toward, index) in &entry.hostility {
            if !keys.contains(toward.as_str()) {
                return Err(DataError::UnknownFaction {
                    owner: format!("{} hostility", entry.key),
                    key: toward.clone(),
                });
            }
            if !(MIN_HOSTILITY..=MAX_HOSTILITY).contains(index) {
                return Err(DataError::HostilityOutOfRange {
                    from: entry.key.clone(),
                    toward: toward.clone(),
                    index: *index,
                });
            }
            hostility.set(&FactionId::new(&entry.key), &FactionId::new(toward), *index);
        }
    }
    let crime_kinds = check_crime_kinds(&file.crime_kinds)?;
    let mut factions = Vec::with_capacity(file.factions.len());
    let mut holders = Vec::new();
    for entry in &file.factions {
        let faction = resolve_faction(entry, &file.role_sets, &keys)?;
        holders.extend(entry_holders(entry, &faction)?);
        factions.push(faction);
    }
    check_parent_chains(&factions)?;
    let legacy = !factions.iter().any(|f| f.kind == FactionKind::County);
    Ok(FactionTable {
        factions,
        hostility,
        holders,
        crime_kinds,
        legacy,
    })
}

fn faction_problem(faction: &str, problem: impl Into<String>) -> DataError {
    DataError::FactionProblem {
        faction: faction.to_string(),
        problem: problem.into(),
    }
}

/// Builds a faction from its entry: its role set and extras merged, its
/// parent and shares checked.
fn resolve_faction(
    entry: &FactionEntry,
    role_sets: &BTreeMap<String, Vec<FactionRole>>,
    keys: &BTreeSet<&str>,
) -> Result<Faction, DataError> {
    let key = entry.key.as_str();
    let mut roles: Vec<FactionRole> = match &entry.role_set {
        Some(set) => role_sets
            .get(set)
            .ok_or_else(|| {
                faction_problem(
                    key,
                    format!("names the role set \"{set}\", which does not exist"),
                )
            })?
            .clone(),
        None => Vec::new(),
    };
    let set_len = roles.len();
    // The set itself must not repeat a key.
    for (i, role) in roles.iter().enumerate() {
        if roles[..i].iter().any(|r| r.key == role.key) {
            return Err(faction_problem(
                key,
                format!("its role set repeats the role \"{}\"", role.key.key()),
            ));
        }
    }
    for (i, extra) in entry.roles.iter().enumerate() {
        if entry.roles[..i].iter().any(|r| r.key == extra.key) {
            return Err(faction_problem(
                key,
                format!("lists the role \"{}\" twice", extra.key.key()),
            ));
        }
        match roles[..set_len].iter().position(|r| r.key == extra.key) {
            Some(index) => roles[index] = extra.clone(),
            None => roles.push(extra.clone()),
        }
    }
    for role in &roles {
        if !good_faction_key(role.key.key()) {
            return Err(faction_problem(
                key,
                format!(
                    "the role key \"{}\" is not valid: use lower-case letters, digits, _ and -",
                    role.key.key()
                ),
            ));
        }
        if role.name.trim().is_empty() {
            return Err(faction_problem(
                key,
                format!("the role \"{}\" has no name", role.key.key()),
            ));
        }
        if role.head && !role.unique {
            return Err(faction_problem(
                key,
                format!("the head role \"{}\" must be unique", role.key.key()),
            ));
        }
    }
    if roles.iter().filter(|r| r.head).count() > 1 {
        return Err(faction_problem(key, "has more than one head role"));
    }
    if roles.iter().filter(|r| r.default).count() > 1 {
        return Err(faction_problem(key, "has more than one default role"));
    }
    let parent = match &entry.parent {
        Some(parent) if parent == key => {
            return Err(faction_problem(key, "is its own parent"));
        }
        Some(parent) if !keys.contains(parent.as_str()) => {
            return Err(DataError::UnknownFaction {
                owner: format!("{key} parent"),
                key: parent.clone(),
            });
        }
        Some(parent) => Some(FactionId::new(parent)),
        None => None,
    };
    if let Some(problem) = entry.defeat.as_ref().and_then(|t| t.problem()) {
        return Err(faction_problem(key, format!("defeat table: {problem}")));
    }
    if entry.defeat.as_ref().is_some_and(|t| t.haunts()) {
        return Err(faction_problem(
            key,
            "defeat table: only a spirit can give Haunt".to_string(),
        ));
    }
    let parent_share = entry.parent_share.unwrap_or(DEFAULT_PARENT_SHARE);
    let child_share = entry.child_share.unwrap_or(DEFAULT_CHILD_SHARE);
    for share in [parent_share, child_share] {
        if share > 100 {
            return Err(faction_problem(
                key,
                format!("a share of {share} is more than 100 percent"),
            ));
        }
    }
    Ok(Faction {
        id: FactionId::new(key),
        name: entry.name.clone(),
        joinable: entry.joinable,
        notes: entry.notes.clone(),
        kind: entry.kind,
        parent,
        roles,
        parent_share,
        child_share,
        active: entry.active,
        surrender: entry.surrender,
        defeat: entry.defeat.clone(),
    })
}

/// The starting holders an entry names, `head` included, checked against
/// the faction's roles. People are checked once the people are loaded.
fn entry_holders(
    entry: &FactionEntry,
    faction: &Faction,
) -> Result<Vec<(FactionId, RoleId, String)>, DataError> {
    let key = entry.key.as_str();
    let mut held: BTreeMap<RoleId, Vec<String>> = BTreeMap::new();
    for (role, people) in &entry.holders {
        held.entry(RoleId::new(role))
            .or_default()
            .extend(people.iter().cloned());
    }
    if let Some(head) = &entry.head {
        let list = held.entry(faction.head_role()).or_default();
        if !list.contains(head) {
            list.push(head.clone());
        }
    }
    let mut out = Vec::new();
    for (role, people) in held {
        let Some(def) = faction.role(&role) else {
            return Err(faction_problem(
                key,
                format!(
                    "gives holders to the role \"{}\", which it does not have",
                    role.key()
                ),
            ));
        };
        for (i, person) in people.iter().enumerate() {
            if people[..i].contains(person) {
                return Err(faction_problem(
                    key,
                    format!("lists \"{person}\" twice as holder of \"{}\"", role.key()),
                ));
            }
        }
        if def.unique && people.len() > 1 {
            return Err(faction_problem(
                key,
                format!(
                    "the role \"{}\" is unique but has {} holders",
                    role.key(),
                    people.len()
                ),
            ));
        }
        for person in people {
            out.push((faction.id.clone(), role.clone(), person));
        }
    }
    Ok(out)
}

/// Refuses a parent chain that loops back on itself.
fn check_parent_chains(factions: &[Faction]) -> Result<(), DataError> {
    let parents: BTreeMap<&FactionId, &FactionId> = factions
        .iter()
        .filter_map(|f| Some((&f.id, f.parent.as_ref()?)))
        .collect();
    for faction in factions {
        let mut seen = BTreeSet::new();
        let mut at = &faction.id;
        while let Some(parent) = parents.get(at) {
            if !seen.insert(*parent) || *parent == &faction.id {
                return Err(faction_problem(
                    faction.id.key(),
                    "its chain of parents loops",
                ));
            }
            at = parent;
        }
    }
    Ok(())
}

/// Checks the crime kinds of a factions file. Empty gives the defaults.
fn check_crime_kinds(kinds: &[CrimeKind]) -> Result<Vec<CrimeKind>, DataError> {
    if kinds.is_empty() {
        return Ok(default_crime_kinds());
    }
    for (i, kind) in kinds.iter().enumerate() {
        let problem = |p: String| faction_problem("crime kinds", p);
        if !good_faction_key(&kind.key) {
            return Err(problem(format!(
                "the crime kind key \"{}\" is not valid",
                kind.key
            )));
        }
        if kinds[..i].iter().any(|k| k.key == kind.key) {
            return Err(problem(format!(
                "two crime kinds share the key \"{}\"",
                kind.key
            )));
        }
        if kind.name.trim().is_empty() {
            return Err(problem(format!(
                "the crime kind \"{}\" has no name",
                kind.key
            )));
        }
        if kind.half_life_days == 0 {
            return Err(problem(format!(
                "the crime kind \"{}\" has a half-life of 0 days",
                kind.key
            )));
        }
    }
    Ok(kinds.to_vec())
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
        rng: Rng::new(start.seed),
        game_seed: Some(start.seed),
        next_fight_id: 0,
        fight: None,
        next_mob_uid: 0,
        carcasses: Vec::new(),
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

/// Turns schedule keys into ids. A span of zero hours is refused. A travel
/// span names both ends of the road or neither, a road joins those ends, and
/// the span's place is the end it walks toward.
fn load_schedule(
    person: &str,
    data: &ScheduleData,
    places: &[Place],
    roads: &[Road],
    lookup: &impl Fn(&str, &str) -> Result<PlaceId, DataError>,
) -> Result<Schedule, DataError> {
    let mut spans = Vec::with_capacity(data.spans.len());
    for span in &data.spans {
        if span.hours == 0 {
            return Err(DataError::EmptySpan {
                person: person.to_string(),
            });
        }
        let place = lookup(&span.place, &format!("{person}'s schedule"))?;
        let site = match span.site.as_deref() {
            Some(key) => {
                let place_data = &places[place.index()];
                Some(
                    place_data
                        .find_site(key)
                        .ok_or_else(|| DataError::UnknownSite {
                            person: person.to_string(),
                            place: place_data.name.clone(),
                            site: key.to_string(),
                        })?,
                )
            }
            None => None,
        };
        let on_the_road = match (&span.road_from, &span.road_to) {
            (None, None) => None,
            (Some(from), Some(to)) => Some(RoadLeg {
                from: lookup(from, &format!("{person}'s schedule"))?,
                to: lookup(to, &format!("{person}'s schedule"))?,
            }),
            _ => {
                return Err(DataError::RoadNeedsTwoEnds {
                    person: person.to_string(),
                })
            }
        };
        if let (Some(leg), Some(from), Some(to)) = (on_the_road, &span.road_from, &span.road_to) {
            if !roads.iter().any(|r| r.joins(leg.from, leg.to)) {
                return Err(DataError::NoRoadForLeg {
                    person: person.to_string(),
                    from: from.clone(),
                    to: to.clone(),
                });
            }
            if place != leg.to {
                return Err(DataError::LegNotToPlace {
                    person: person.to_string(),
                });
            }
            if site.is_some() {
                return Err(DataError::SiteOnTheRoad {
                    person: person.to_string(),
                });
            }
        }
        spans.push(Span {
            hours: span.hours,
            whereabouts: Whereabouts {
                place,
                site,
                on_the_road,
            },
        });
    }
    Ok(Schedule { spans })
}

/// Checks a dialogue tree and reports the first problem found. `sprites` are
/// the person's pictures, `place_sites` the keys of the sites in their
/// place, and `factions` the factions the world has.
pub fn check_tree(
    tree: &DialogueTree,
    sprites: &[Sprite],
    place_sites: &[String],
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    if tree.entries.is_empty() {
        return Err(TreeProblem::NoEntries);
    }
    for (i, node) in tree.nodes.iter().enumerate() {
        if tree.nodes[..i].iter().any(|n| n.key == node.key) {
            return Err(TreeProblem::DuplicateNode(node.key.clone()));
        }
        if node.key.contains('/') || node.key == crate::quest::BACK {
            return Err(TreeProblem::ReservedNodeKey(node.key.clone()));
        }
    }
    let leads_to = tree.entries.iter().map(|e| Some(&e.node)).chain(
        tree.nodes
            .iter()
            .flat_map(|n| n.choices.iter().map(|c| c.next.as_ref())),
    );
    // `<back>` returns to a hub, and `quest/node` is a quest's node, which
    // the quest's loader checks.
    for target in leads_to
        .flatten()
        .filter(|t| t.as_str() != crate::quest::BACK && !t.contains('/'))
    {
        if tree.node(target).is_none() {
            return Err(TreeProblem::MissingNode(target.clone()));
        }
    }
    for entry in &tree.entries {
        check_condition(&entry.when, place_sites, factions)?;
    }
    for node in &tree.nodes {
        if let Some(name) = &node.sprite {
            if !sprites.iter().any(|s| &s.name == name) {
                return Err(TreeProblem::UnknownSprite(name.clone()));
            }
        }
        for choice in &node.choices {
            check_condition(&choice.when, place_sites, factions)?;
            for action in &choice.actions {
                check_action(action, factions)?;
            }
        }
    }
    Ok(())
}

/// Checks a list of topics: keys, conditions, actions, flags, and that
/// each leads to a node of `nodes` (the person's tree, or the quest's nodes
/// for them), to `<back>`, to a quest node, or to the end.
pub fn check_topics(
    topics: &[Topic],
    nodes: &[crate::dialogue::Node],
    place_sites: &[String],
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    for (i, topic) in topics.iter().enumerate() {
        if topic.key.trim().is_empty() {
            return Err(TreeProblem::Blank("a topic's key"));
        }
        if topic.key.contains('/') {
            return Err(TreeProblem::ReservedNodeKey(topic.key.clone()));
        }
        if topics[..i].iter().any(|t| t.key == topic.key) {
            return Err(TreeProblem::DuplicateTopic(topic.key.clone()));
        }
        if let Some(flag) = &topic.while_flag {
            check_flag(flag)?;
        }
        check_choice(&topic.choice, place_sites, factions)?;
        if let Some(next) = &topic.choice.next {
            let known = next == crate::quest::BACK
                || next.contains('/')
                || nodes.iter().any(|n| &n.key == next);
            if !known {
                return Err(TreeProblem::MissingNode(next.clone()));
            }
        }
    }
    Ok(())
}

/// Checks a choice's condition and actions.
pub(crate) fn check_choice(
    choice: &crate::dialogue::Choice,
    place_sites: &[String],
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    check_condition(&choice.when, place_sites, factions)?;
    for action in &choice.actions {
        check_action(action, factions)?;
    }
    Ok(())
}

fn check_flag(flag: &str) -> Result<(), TreeProblem> {
    if flag.trim().is_empty() {
        Err(TreeProblem::BlankFlag)
    } else {
        Ok(())
    }
}

/// Reports a reveal that the game would refuse.
fn check_knowledge(knowledge: &Knowledge) -> Result<(), TreeProblem> {
    knowledge
        .check()
        .map_err(|error| TreeProblem::BadKnowledge(error.to_string()))
}

/// Reports an action that would fail every time it is picked. Quest,
/// person and topic keys are checked only for being blank here; the quest
/// loader checks that they exist.
pub(crate) fn check_action(action: &Action, factions: &[FactionId]) -> Result<(), TreeProblem> {
    let blank = |text: &str, what: &'static str| {
        if text.trim().is_empty() {
            Err(TreeProblem::Blank(what))
        } else {
            Ok(())
        }
    };
    match action {
        Action::StartQuest(quest) | Action::RevealQuest(quest) | Action::FailQuest(quest) => {
            blank(quest, "a quest's key")
        }
        Action::SetQuestStage { quest, stage } => {
            blank(quest, "a quest's key")?;
            blank(stage, "a stage's key")
        }
        Action::Signal { quest, name } => {
            blank(quest, "a quest's key")?;
            blank(name, "a signal's name")
        }
        Action::AddTopic { person, topic } | Action::RemoveTopic { person, topic } => {
            if let Some(person) = person {
                blank(person, "a person's key")?;
            }
            blank(topic, "a topic's key")
        }
        Action::JoinFaction { faction, .. } | Action::LeaveFaction(faction)
            if !factions.contains(faction) =>
        {
            Err(TreeProblem::UnknownFaction(faction.key().to_string()))
        }
        Action::JoinFaction { .. } | Action::LeaveFaction(_) => Ok(()),
        Action::ChangeHostility { from, .. } if !factions.contains(from) => {
            Err(TreeProblem::UnknownFaction(from.key().to_string()))
        }
        Action::ChangeHostility { toward, .. } if !factions.contains(toward) => {
            Err(TreeProblem::UnknownFaction(toward.key().to_string()))
        }
        Action::SetFlag(flag) | Action::ClearFlag(flag) => check_flag(flag),
        Action::WriteJournal(text) if text.trim().is_empty() => Err(TreeProblem::BlankJournal),
        Action::WriteJournal(_) => Ok(()),
        Action::ChangeHostility { from, toward, .. } if from == toward => {
            Err(TreeProblem::HostilityTowardItself(from.clone()))
        }
        Action::ChangeHostility { .. } => Ok(()),
        Action::GiveItem { item, .. } | Action::TakeItem { item, .. } if item.trim().is_empty() => {
            Err(TreeProblem::BlankItemName)
        }
        Action::GiveItem { .. } | Action::TakeItem { .. } => Ok(()),
        Action::GrantItem(item) => item
            .check_pack()
            .map_err(|error| TreeProblem::BadGrantedItem(error.to_string())),
        Action::Reveal(knowledge) => check_knowledge(knowledge),
        Action::AssignRole { faction, .. }
        | Action::RemoveRole { faction, .. }
        | Action::PardonCrimes(faction)
            if !factions.contains(faction) =>
        {
            Err(TreeProblem::UnknownFaction(faction.key().to_string()))
        }
        Action::RecordCrime { kind } if kind.trim().is_empty() => Err(TreeProblem::BlankCrimeKind),
        Action::AssignRole { .. }
        | Action::RemoveRole { .. }
        | Action::PardonCrimes(_)
        | Action::RecordCrime { .. } => Ok(()),
        Action::ChangeAttitude(_)
        | Action::SetAttitude(_)
        | Action::Recruit
        | Action::Dismiss
        | Action::SetRecruitable(_)
        | Action::StartCombat => Ok(()),
    }
}

/// Walks a condition and everything nested inside it.
pub(crate) fn check_condition(
    condition: &Condition,
    place_sites: &[String],
    factions: &[FactionId],
) -> Result<(), TreeProblem> {
    let blank = |text: &str, what: &'static str| {
        if text.trim().is_empty() {
            Err(TreeProblem::Blank(what))
        } else {
            Ok(())
        }
    };
    match condition {
        Condition::QuestRunning(quest) | Condition::QuestEnded { quest, .. } => {
            blank(quest, "a quest's key")
        }
        Condition::QuestAt { quest, stage } | Condition::QuestVisited { quest, stage } => {
            blank(quest, "a quest's key")?;
            blank(stage, "a stage's key")
        }
        Condition::ObjectiveDone { quest, objective } => {
            blank(quest, "a quest's key")?;
            blank(objective, "an objective's key")
        }
        Condition::HasTopic(topic) => blank(topic, "a topic's key"),
        Condition::PersonDead(person) => blank(person, "a person's key"),
        Condition::About { person, cond } => {
            blank(person, "a person's key")?;
            // The other person's place is not known here, so a site test
            // inside cannot be checked against it.
            check_condition(cond, &[], factions).or_else(|problem| match problem {
                TreeProblem::UnknownSite(_) => Ok(()),
                problem => Err(problem),
            })
        }
        Condition::PlayerInFaction(faction) if !factions.contains(faction) => {
            Err(TreeProblem::UnknownFaction(faction.key().to_string()))
        }
        Condition::PlayerInFaction(_) => Ok(()),
        Condition::All(inner) | Condition::Any(inner) => inner
            .iter()
            .try_for_each(|c| check_condition(c, place_sites, factions)),
        Condition::Not(inner) => check_condition(inner, place_sites, factions),
        Condition::FactionHostility { from, toward, .. } => {
            match [from, toward].into_iter().find(|f| !factions.contains(f)) {
                Some(unknown) => Err(TreeProblem::UnknownFaction(unknown.key().to_string())),
                None => Ok(()),
            }
        }
        Condition::IsFactionHead(faction)
        | Condition::HasRole { faction, .. }
        | Condition::IsWithin(faction)
        | Condition::FactionActive(faction)
        | Condition::OpenCrimes { faction, .. }
            if !factions.contains(faction) =>
        {
            Err(TreeProblem::UnknownFaction(faction.key().to_string()))
        }
        Condition::Flag(flag) => check_flag(flag),
        Condition::HourBetween { from, to } => {
            match [*from, *to].into_iter().find(|h| *h >= HOURS_PER_DAY) {
                Some(hour) => Err(TreeProblem::BadHour(hour)),
                None => Ok(()),
            }
        }
        Condition::PartyAtSite(key) if !place_sites.contains(key) => {
            Err(TreeProblem::UnknownSite(key.clone()))
        }
        Condition::Knows(knowledge) => check_knowledge(knowledge),
        Condition::PartyAtSite(_)
        | Condition::Always
        | Condition::Attitude(_)
        | Condition::Hostility(_)
        | Condition::Friendliness(_)
        | Condition::Bucket(_)
        | Condition::IsFactionHead(_)
        | Condition::HasRole { .. }
        | Condition::IsWithin(_)
        | Condition::FactionActive(_)
        | Condition::OpenCrimes { .. }
        | Condition::IsFollower
        | Condition::InParty
        | Condition::Recruitable
        | Condition::Dismissed
        | Condition::PlayerHas { .. }
        | Condition::NpcHas { .. } => Ok(()),
    }
}

/// The keys of nodes that no entry and no choice leads to, in tree order.
/// The editor warns about these. They are not an error.
pub fn unreachable_nodes(tree: &DialogueTree) -> Vec<String> {
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    let mut pending: Vec<&str> = tree.entries.iter().map(|e| e.node.as_str()).collect();
    while let Some(key) = pending.pop() {
        if !reached.insert(key) {
            continue;
        }
        if let Some(node) = tree.node(key) {
            pending.extend(node.choices.iter().filter_map(|c| c.next.as_deref()));
        }
    }
    tree.nodes
        .iter()
        .filter(|n| !reached.contains(n.key.as_str()))
        .map(|n| n.key.clone())
        .collect()
}

/// Reads every `*.ron` file in `dir` as a people file: the file name without
/// `.ron` and the text, sorted by name. A folder that is not there gives an
/// empty list, since people files are optional.
pub fn read_people_dir(dir: &Path) -> std::io::Result<Vec<(String, String)>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("ron") || !path.is_file() {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
            continue;
        };
        files.push((name.to_string(), std::fs::read_to_string(&path)?));
    }
    files.sort();
    Ok(files)
}

/// The text of a people file for one person, in pretty RON.
pub fn person_file_text(file: &PersonFile) -> String {
    ron::ser::to_string_pretty(file, ron::ser::PrettyConfig::default())
        .expect("a person file is plain data and always serialises")
}

/// Turns a person in a loaded world back into the key-based shape a data
/// file writes, so the editor can open anyone from the main file.
pub fn person_file_of(world: &World, id: PersonId) -> PersonFile {
    let person = &world.people[id.index()];
    let place_key = |place: PlaceId| world.places[place.index()].key.clone();
    let site_key =
        |place: PlaceId, site: SiteId| world.places[place.index()].sites[site.index()].key.clone();
    let spans = person
        .schedule
        .spans
        .iter()
        .map(|span| {
            let at = &span.whereabouts;
            SpanData {
                hours: span.hours,
                place: place_key(at.place),
                site: at.site.map(|site| site_key(at.place, site)),
                road_from: at.on_the_road.map(|leg| place_key(leg.from)),
                road_to: at.on_the_road.map(|leg| place_key(leg.to)),
            }
        })
        .collect();
    PersonFile {
        key: person.key.clone(),
        name: person.name.clone(),
        title: person.title.clone(),
        at: place_key(person.at),
        site: person.site.map(|site| site_key(person.at, site)),
        in_party: person.in_party,
        recruitable: person.recruitable,
        sheet: person.sheet.clone(),
        dialogue: person.dialogue.clone(),
        schedule: ScheduleData { spans },
        tree: person.tree.clone(),
        sprites: person.sprites.clone(),
        travel_mode: person.travel_mode,
        topics: person.topics.clone(),
    }
}

/// The people files with `file` in place of any of the same key, or added
/// when none has it. The editor tests a person in the world that would
/// result from saving them.
pub(crate) fn with_person_file(
    people: &[(String, String)],
    file: &PersonFile,
) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = people
        .iter()
        .filter(|(name, _)| name != &file.key)
        .cloned()
        .collect();
    all.push((file.key.clone(), person_file_text(file)));
    all
}

/// Loads the main file with `file` saved as a people file, and reports what
/// is wrong. This is the editor's gate before it writes a file.
pub fn check_person_file(
    main: &str,
    factions: Option<&str>,
    people: &[(String, String)],
    file: &PersonFile,
) -> Result<(), DataError> {
    load_world_with(main, factions, &with_person_file(people, file)).map(|_| ())
}

/// Loads the main file with `factions` as the factions file, and reports
/// what is wrong. This is the editor's gate before it writes the factions
/// file: every sheet, tree and head is checked against it.
pub fn check_factions_file(
    main: &str,
    factions: &str,
    people: &[(String, String)],
) -> Result<(), DataError> {
    load_world_with(main, Some(factions), people).map(|_| ())
}
