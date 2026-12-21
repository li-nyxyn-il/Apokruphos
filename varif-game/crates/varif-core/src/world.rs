//! The state of the world: tables of places, roads and people, plus the party.

use crate::calendar::{Date, DAYS_PER_YEAR, HOURS_PER_DAY, MINUTES_PER_DAY, MINUTES_PER_HOUR};
use crate::character::{Character, Role};
use crate::crime::CrimeRecord;
use crate::crossing::{Crossing, CrossingChange};
use crate::dialogue::{
    default_tree, Action, Choice, Condition, DialogueTree, Node, Sprite, Topic, TopicPlace,
    DEFAULT_START,
};
use crate::faction::{
    default_crime_kinds, legacy_factions, CrimeKind, Faction, FactionId, Hostility, RoleId,
};
use crate::fatigue::Activity;
use crate::ids::{PersonId, PlaceId, SiteId};
use crate::knowledge::PlayerKnowledge;
use crate::npc::{DialogueLine, Standing};
use crate::quest::{QuestDef, QuestState, BACK};
use crate::region::{legacy_regions, Region, RegionId};
use crate::rng::Rng;
use crate::schedule::{Schedule, Whereabouts};
use crate::sky::Sky;
use crate::town::{CellPos, TownGrid, TownWalk, INTERACTION_RANGE};
use crate::units::{time_on_foot, Distance, GameMinutes, Terrain, TravelMode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaceKind {
    /// One of the cities of the Great Atzch Road, with a Krypt and a nedia.
    TempleCity,
    Town,
    Landmark,
}

/// What makes a temple city a story hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Temple {
    /// The Beyond whose Krypt stands here, for example "Phionyx".
    pub krypt_of: String,
    /// The rite of the Pylgrymage performed here, if the notes name one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rite: Option<String>,
    /// What the nedia teaches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nedia: Vec<String>,
    /// True while the temple lies in ruins.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ruined: bool,
}

/// What kind of location a site inside a place is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiteKind {
    /// Where a party comes in from the road. A place may have several.
    Gate,
    Inn,
    /// A Krypt or other house of a Beyond.
    Temple,
    /// A school of a nedia.
    Nedia,
    /// The city court, where the governor rules civil affairs.
    Court,
    Palace,
    /// The house or estate of a Line.
    Residence,
    Market,
    /// Anything else worth walking to.
    Landmark,
}

/// A location inside a place that the party can walk to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    /// A short lowercase name used in data files and at the command line.
    /// Only needs to be unique within its place.
    pub key: String,
    pub name: String,
    pub kind: SiteKind,
    /// For a gate: the keys of the places whose roads come in by this gate.
    /// A party arriving from a place no gate names comes in by the first gate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// A short lowercase name used in data files and at the command line.
    pub key: String,
    pub name: String,
    pub kind: PlaceKind,
    /// The key of the region the place is in, from the world's list of
    /// regions. `None` where the region is not decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<RegionId>,
    /// The county faction the place lies in, whose law it keeps. A crime
    /// here is recorded by it too ([`crate::crime`]). `None` where it is
    /// not decided or the place is outside the Umbara.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub county: Option<FactionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temple: Option<Temple>,
    /// The locations inside the place. Empty for a place with nowhere to walk
    /// to; otherwise there is at least one gate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<Site>,
    /// Set by the author when no road is meant to reach this place, so the
    /// data checks do not warn that it cannot be reached. Written only when
    /// set.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unconnected: bool,
    /// How high the place lies, in metres. A night spent at or above
    /// [`crate::combat::MOUNTAIN_ELEVATION`] is a night in the mountains,
    /// which brings a haunting spirit back (combat spec 9.1). `None` where
    /// it is not set, which counts as low ground. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation: Option<u32>,
    /// The author's notes on the place: lore, sources and `ASSUMPTION`s.
    /// The editor shows and keeps them; the rules never read them. Written
    /// only when there are any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The rule layers of the place's walkable map, when it has one. Data
    /// files keep grids in `towns.ron`; loading checks each and puts it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<TownGrid>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Place {
    pub fn site(&self, id: SiteId) -> Option<&Site> {
        self.sites.get(id.index())
    }

    /// The gate a party coming from the place with key `from_key` enters by:
    /// the gate that faces it, or else the first gate. `None` if the place
    /// has no gates.
    pub fn gate_for(&self, from_key: Option<&str>) -> Option<SiteId> {
        let gates = || {
            self.sites
                .iter()
                .enumerate()
                .filter(|(_, s)| s.kind == SiteKind::Gate)
        };
        let facing =
            from_key.and_then(|key| gates().find(|(_, s)| s.faces.iter().any(|f| f == key)));
        facing
            .or_else(|| gates().next())
            .map(|(i, _)| SiteId(i as u32))
    }

    /// The grid cell a site stands on, when the place has a grid.
    pub fn site_cell(&self, id: SiteId) -> Option<(u32, u32)> {
        self.grid.as_ref()?.site_cell(&self.site(id)?.key)
    }

    /// The first site, in the order of the place's sites, standing on `cell`.
    pub fn site_at_cell(&self, cell: (u32, u32)) -> Option<SiteId> {
        let grid = self.grid.as_ref()?;
        self.sites
            .iter()
            .position(|site| grid.site_cell(&site.key) == Some(cell))
            .map(|i| SiteId(i as u32))
    }

    /// Finds a site by its key or its name, ignoring case and a leading "the".
    pub fn find_site(&self, text: &str) -> Option<SiteId> {
        let wanted = text.trim().to_lowercase();
        let wanted = wanted.strip_prefix("the ").unwrap_or(&wanted);
        self.sites
            .iter()
            .position(|s| s.key.to_lowercase() == wanted || s.name.to_lowercase() == wanted)
            .map(|i| SiteId(i as u32))
    }
}

/// A road joins two places and can be walked in either direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RoadText")]
pub struct Road {
    pub a: PlaceId,
    pub b: PlaceId,
    /// How long the road is.
    pub length: Distance,
    /// The chance out of 100 of an encounter, once for each calendar day a
    /// travel order spends on this road.
    pub encounter_chance: u32,
}

/// A road as a save writes it. A save from before lengths were
/// [`Distance`]s has whole `leagues` instead of a `length`.
#[derive(Deserialize)]
struct RoadText {
    a: PlaceId,
    b: PlaceId,
    #[serde(default)]
    length: Distance,
    #[serde(default)]
    leagues: u32,
    encounter_chance: u32,
}

impl From<RoadText> for Road {
    fn from(text: RoadText) -> Road {
        Road {
            a: text.a,
            b: text.b,
            length: legacy_length(text.length, text.leagues),
            encounter_chance: text.encounter_chance,
        }
    }
}

/// The length a save gives, plus its old whole leagues. A save writes one or
/// the other, and the one it leaves out reads as zero.
fn legacy_length(length: Distance, leagues: u32) -> Distance {
    length + Distance::from_leagues(leagues)
}

impl Road {
    pub fn joins(&self, x: PlaceId, y: PlaceId) -> bool {
        (self.a == x && self.b == y) || (self.a == y && self.b == x)
    }

    /// How long walking the road takes.
    pub fn time_on_foot(self) -> GameMinutes {
        time_on_foot(self.length)
    }

    /// How long the road takes in `mode`.
    pub fn time_by(self, mode: TravelMode) -> GameMinutes {
        mode.time_for(Terrain::Road, self.length)
    }

    /// The far end of the road as seen from `from`, if the road touches it.
    pub fn other_end(&self, from: PlaceId) -> Option<PlaceId> {
        if self.a == from {
            Some(self.b)
        } else if self.b == from {
            Some(self.a)
        } else {
            None
        }
    }
}

/// The shortest way by road from one place to another, from [`World::reachable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub to: PlaceId,
    /// The total length of the route.
    pub length: Distance,
    /// How long it takes in the party's travel mode.
    pub time: GameMinutes,
    /// How many roads the route walks.
    pub roads: u32,
    /// The neighbouring place to travel to first.
    pub first_step: PlaceId,
}

/// The choice with its `next` written in full: inside a quest's dialogue a
/// bare node key means that quest's node, `quest/node`.
fn qualified(mut choice: Choice, quest: Option<&str>) -> Choice {
    if let (Some(quest), Some(next)) = (quest, &choice.next) {
        if next != BACK && !next.contains('/') {
            choice.next = Some(format!("{quest}/{next}"));
        }
    }
    choice
}

/// A choice on offer, with the id of the topic it came from, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offered {
    pub choice: Choice,
    pub topic: Option<String>,
}

/// One way from a place to another along a chain of roads, from
/// [`World::routes_between`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Itinerary {
    /// Every place the party walks to in turn. The last is the destination;
    /// the place it sets out from is left out.
    pub stops: Vec<PlaceId>,
    pub length: Distance,
    /// How long it takes in the party's travel mode.
    pub time: GameMinutes,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub key: String,
    pub name: String,
    /// How they are known in a place: "Pylgrym", "Innkeeper". The player,
    /// NPC and follower distinction lives on the sheet's [`crate::character::Role`].
    pub title: String,
    pub at: PlaceId,
    /// True for the player and for followers travelling with the party.
    #[serde(default)]
    pub in_party: bool,
    /// True for someone who can be asked to join the party. When the party
    /// arrives where they are, an [`crate::Event::RecruitOffered`] asks.
    #[serde(default)]
    pub recruitable: bool,
    /// Where inside [`Person::at`] they stand, when that place has sites.
    /// `None` for a follower travelling with the party, and for someone in a
    /// place with nowhere to walk to.
    #[serde(default)]
    pub site: Option<SiteId>,
    /// The shared character sheet. A person named only as cast leaves it empty.
    #[serde(default)]
    pub sheet: Option<Character>,
    /// Lines only this person has, on top of the world's general dialogue.
    #[serde(default)]
    pub dialogue: Vec<DialogueLine>,
    /// Where they are across the hours. Empty for someone who stays at
    /// [`Person::at`]. Replaced at runtime with [`crate::Command::SetSchedule`].
    /// A lookup reads this schedule and the world clock; it does not tick
    /// anyone forward.
    #[serde(default)]
    pub schedule: Schedule,
    /// A scripted conversation. Without one they talk through
    /// [`crate::default_tree`] of the general lines and their own.
    #[serde(default)]
    pub tree: Option<DialogueTree>,
    /// Named pictures the person can be shown with.
    #[serde(default)]
    pub sprites: Vec<Sprite>,
    /// True while this person is a follower the party dismissed. Recruiting
    /// them again clears it. A dialogue condition reads it, so a tree can
    /// offer a way back.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dismissed: bool,
    /// What joining the party set aside, kept while they follow so that
    /// dismissal can give it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_joining: Option<BeforeJoining>,
    /// Where a dismissed follower stays until their schedule next moves
    /// them. Saves from before step 12a only: dismissal now sets
    /// [`Person::homeward`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stay: Option<Stay>,
    /// A dismissed follower's way home ([`crate::trip`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homeward: Option<Homeward>,
    /// How they travel when they choose their own way: home after being
    /// dismissed, or round a closed crossing. On foot unless their data
    /// says otherwise.
    #[serde(default, skip_serializing_if = "is_on_foot")]
    pub travel_mode: TravelMode,
    /// Killed ([`crate::Command::Kill`]). A dead person is not nearby,
    /// cannot be talked to, and leaves the party.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dead: bool,
    /// Their own topics, shown while attached or while their flag is set
    /// ([`Topic::while_flag`]). A quest's topics live in its own file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<Topic>,
}

/// Travel modes are on foot unless written otherwise.
pub(crate) fn is_on_foot(mode: &TravelMode) -> bool {
    *mode == TravelMode::OnFoot
}

/// A dismissed follower's way home: from where they were dismissed to where
/// their schedule, or their post, had them at that minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Homeward {
    pub from: PlaceId,
    pub from_site: Option<SiteId>,
    pub to: PlaceId,
    pub to_site: Option<SiteId>,
    /// The minute they set off, counted from minute 0 of year 0.
    pub since: u64,
}

/// What joining the party overwrites, saved when someone joins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeforeJoining {
    /// Their role on joining. Dismissal gives back whether they were a
    /// follower; the attitude they earned while following is kept.
    pub role: Option<Role>,
    pub primary: Option<FactionId>,
    pub secondary: Vec<FactionId>,
    pub recruitable: bool,
    /// Their stored post: the place and site they keep when their schedule
    /// is empty.
    pub at: PlaceId,
    pub site: Option<SiteId>,
}

/// Where a dismissed follower stays, from the moment they were dismissed
/// until the clock reaches `until_hour` (an absolute hour), when their
/// schedule's span next changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stay {
    pub place: PlaceId,
    pub site: Option<SiteId>,
    pub until_hour: u64,
}

impl Person {
    pub fn is_player(&self) -> bool {
        self.sheet
            .as_ref()
            .is_some_and(|sheet| sheet.role.is_player())
    }

    pub fn is_follower(&self) -> bool {
        self.sheet
            .as_ref()
            .is_some_and(|sheet| sheet.role.is_follower())
    }
}

/// A walk that is under way. The player orders a span of time. That order
/// covers the distance walked in it, then stops. The party may camp, sleep,
/// and pack up before the next order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "JourneyText")]
pub struct Journey {
    pub from: PlaceId,
    pub to: PlaceId,
    /// The length of the road.
    pub length: Distance,
    /// How much of it is already behind the party.
    pub walked: Distance,
    pub encounter_chance: u32,
    /// The last calendar day a road encounter was rolled on this journey,
    /// so multiple orders on the same day roll at most once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_encounter_roll: Option<Date>,
}

/// The party off the road (C2 step 36): the world cell it stands on, the
/// journey it stepped off, what is left over of a minute, and the last day
/// an encounter was rolled for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffRoad {
    pub cell: crate::space::WorldCell,
    /// The journey the party stepped off, as it was then. Coming back onto
    /// that road takes it up again.
    pub left: Journey,
    /// Quarter-seconds walked toward the next whole minute
    /// ([`crate::offroad::QUARTERS_PER_MINUTE`]).
    #[serde(default)]
    pub carry: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_encounter_roll: Option<Date>,
}

/// A journey as a save writes it. A save from before lengths were
/// [`Distance`]s has whole `leagues` and `leagues_walked` instead.
#[derive(Deserialize)]
struct JourneyText {
    from: PlaceId,
    to: PlaceId,
    #[serde(default)]
    length: Distance,
    #[serde(default)]
    walked: Distance,
    #[serde(default)]
    leagues: u32,
    #[serde(default)]
    leagues_walked: u32,
    encounter_chance: u32,
    #[serde(default)]
    last_encounter_roll: Option<Date>,
}

impl From<JourneyText> for Journey {
    fn from(text: JourneyText) -> Journey {
        Journey {
            from: text.from,
            to: text.to,
            length: legacy_length(text.length, text.leagues),
            walked: legacy_length(text.walked, text.leagues_walked),
            encounter_chance: text.encounter_chance,
            last_encounter_roll: text.last_encounter_roll,
        }
    }
}

impl Journey {
    /// The length of road still ahead.
    pub fn left(self) -> Distance {
        self.length - self.walked
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub date: Date,
    pub at: PlaceId,
    pub text: String,
}

/// How the world clock moves. Stored on the world. The core never reads the
/// operating system clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TimeMode {
    /// The host passes elapsed minutes into [`crate::World::advance`].
    /// Passive time moves the clock only while it is not paused.
    RealTime,
    /// Passive elapsed time does nothing. Time moves when a command spends
    /// it, or on an explicit step.
    #[default]
    TurnBased,
}

impl TimeMode {
    /// The other mode, for a control that switches.
    pub fn other(self) -> TimeMode {
        match self {
            TimeMode::RealTime => TimeMode::TurnBased,
            TimeMode::TurnBased => TimeMode::RealTime,
        }
    }
}

impl fmt::Display for TimeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimeMode::RealTime => write!(f, "real time"),
            TimeMode::TurnBased => write!(f, "turn-based"),
        }
    }
}

fn default_time_scale() -> u32 {
    1
}

fn yes() -> bool {
    true
}

/// One answer the player can give right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogueOption {
    /// What the player says.
    pub text: String,
    /// The name of the bucket the choice is gated on, when it is gated on one
    /// bucket alone. Empty otherwise.
    pub label: String,
}

/// Everything that is true of the world at one moment.
///
/// The fields are public so that a front end can read them freely. Change the
/// world only through [`World::apply`], except the host may pass elapsed
/// minutes to [`World::advance`] while [`TimeMode::RealTime`] is set and the
/// clock is not paused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct World {
    pub date: Date,
    /// The hour of the day, from 0 to 23. This is the world's clock, together
    /// with [`World::date`], [`World::minute`] and [`World::second`].
    /// Serialized with the world. Only [`World::advance`] and
    /// [`World::advance_seconds`] move it.
    #[serde(default)]
    pub hour: u32,
    /// The minute of the hour, from 0 to 59. Serialized with the date and the
    /// hour. Schedules ignore it and keep using the absolute hour.
    #[serde(default)]
    pub minute: u32,
    /// The second of the minute, from 0 to 59. Only real time counts
    /// seconds ([`World::advance_seconds`]), so that a walk across a town
    /// moves while the minute runs. Everything else still goes by minutes.
    #[serde(default)]
    pub second: u32,
    /// True when the party has walked a town grid during the minute that is
    /// running, counted second by second. The minute's end charges it as a
    /// minute of walking.
    #[serde(default)]
    pub walked_this_minute: bool,
    /// Real time or turn-based.
    #[serde(default)]
    pub time_mode: TimeMode,
    /// Game minutes per real minute while the clock is in real time. One
    /// matches the host clock. The host multiplies its own elapsed time by
    /// this before calling [`World::advance`]. Camp, sleep, travel, and the
    /// other commands that spend time are not scaled. The core does not
    /// read the operating system clock. Change it with
    /// [`crate::Command::SetTimeScale`].
    #[serde(default = "default_time_scale")]
    pub time_scale: u32,
    /// Set when an event needs the player. Real-time elapsed time does
    /// nothing while this is set. A command that spends time clears it, and
    /// sets it again if that command stops on a new event.
    #[serde(default)]
    pub clock_paused: bool,
    /// True once a command has been accepted or the clock has moved. Until
    /// then the player can choose who they are
    /// ([`crate::Command::ConfigurePlayer`]). A save from before this was
    /// kept is of a journey under way.
    #[serde(default = "yes")]
    pub journey_started: bool,
    pub rng: Rng,
    /// The seed the world was made from, kept apart from [`World::rng`] so
    /// that keyed draws ([`crate::rng::derive`]) never take a number off the
    /// shared stream. `None` only in a save from before it was kept, until
    /// reading settles it; read it with [`World::game_seed`].
    #[serde(default)]
    pub game_seed: Option<u64>,
    /// The id the next fight gets. Each fight's seed is derived from the
    /// game seed and its id ([`World::open_fight_seed`]).
    #[serde(default)]
    pub next_fight_id: u32,
    /// The fight in progress, if any ([`crate::combat`]). Saved with the
    /// world; a fight is only ever saved between rounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fight: Option<crate::combat::ActiveFight>,
    /// The uid the next animal in a fight gets (C5).
    #[serde(default)]
    pub next_mob_uid: u32,
    /// Dead animals lying where they fell until they spoil (C5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carcasses: Vec<crate::mob::Carcass>,
    /// The chunks whose roaming animals the party has killed or driven off,
    /// and the day it did ([`crate::roam::CLEARED_DAYS`]).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub cleared: std::collections::BTreeMap<crate::space::ChunkCoord, u64>,
    /// Where each place sits on the strategic map (`map_layout.ron`), by
    /// place key, in map cells. The sun reads it for smooth latitude
    /// (Casimir, 16 Dec 2026: "Read the map file"). The front end sets it
    /// with [`World::set_map_layout`]; it is not saved, so moving a place on
    /// the map moves its sun. Empty: every region's own latitude stands.
    #[serde(skip)]
    pub map_positions: BTreeMap<String, (i32, i32)>,
    /// Each drawn road's biomes along its line, for the encounter tables
    /// ([`crate::encounter`]). The front end sets it from the biome map with
    /// [`World::set_road_biomes`]; it is not saved. Empty: every road meets
    /// species by their own road weight.
    #[serde(skip)]
    pub road_biomes: crate::encounter::RoadBiomes,
    /// The biome map, for the encounter tables off the road. The front end
    /// sets it with [`World::set_field_biomes`]; it is not saved. `None`:
    /// off the road every encounter is by road weight, at
    /// [`crate::offroad::OFF_ROAD_ENCOUNTER_CHANCE`].
    #[serde(skip)]
    pub field_biomes: Option<std::sync::Arc<crate::encounter::FieldBiomes>>,
    /// The id the next carcass gets.
    #[serde(default)]
    pub next_carcass_id: u32,
    /// Each party member's horse, once they have ridden into a fight (C7).
    /// PLACEHOLDER until owned horses exist (Mob7).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub horses: BTreeMap<PersonId, crate::mob::Horse>,
    /// The spirits haunting the player, one record each (combat spec 9.1,
    /// C8). See [`crate::combat::Haunt`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub haunts: Vec<crate::combat::Haunt>,
    /// The id the next haunting spirit gets.
    #[serde(default)]
    pub next_spirit_id: u32,
    /// How much the haunts have taken off the player's maximum resilience,
    /// so that it can be given back when one ends.
    #[serde(default)]
    pub haunt_penalty: u32,
    pub places: Vec<Place>,
    pub roads: Vec<Road>,
    pub people: Vec<Person>,
    pub party_at: PlaceId,
    /// Where inside `party_at` the party stands, if the place has sites.
    /// `None` while on the road or in a place with nowhere to walk to.
    #[serde(default)]
    pub party_site: Option<SiteId>,
    /// Where on the town grid of `party_at` the party stands, in sixteenths
    /// of a cell. `None` on the road and in a place without a grid.
    #[serde(default)]
    pub party_pos: Option<CellPos>,
    /// The walk across the town grid in progress, if any. Time moves the
    /// party along it; see [`World::advance`].
    #[serde(default)]
    pub town_walk: Option<TownWalk>,
    /// The NPCs walking across a town grid to the site their schedule moved
    /// them to, and how far along they are. See [`World::npc_pos`].
    #[serde(default)]
    pub npc_walks: BTreeMap<PersonId, TownWalk>,
    /// True while a camp is pitched. Making camp does not pass the night, and
    /// the party must pack the camp up before it can travel.
    pub camped: bool,
    pub journal: Vec<JournalEntry>,
    /// The walk in progress, if the party is between places. While it is
    /// `Some`, the next travel order continues toward `to`.
    #[serde(default)]
    pub journey: Option<Journey>,
    /// Where the party stands off the road, if it has stepped off one in
    /// the generated world (C2 step 36). While it is `Some`, `journey` is
    /// `None`, and the journey it left waits here to be taken up again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_road: Option<OffRoad>,
    /// How the party travels: on foot, on horseback or by caravan. Change it
    /// with [`crate::Command::SetTravelMode`].
    #[serde(default)]
    pub travel_mode: TravelMode,
    /// What the party is doing while a command moves the clock, for fatigue.
    /// Idle between commands, so it is not saved.
    #[serde(skip)]
    pub activity: Activity,
    /// How hostile each faction is toward each other faction right now.
    /// A new world starts from its starting table, and the numbers change
    /// with the world.
    #[serde(default)]
    pub hostility: Hostility,
    /// The factions of this world, in the order they are shown. A save keeps
    /// its own. One from before factions were data gets the four old ones.
    #[serde(default = "legacy_factions")]
    pub factions: Vec<Faction>,
    /// The regions of this world, in the order they are listed. A save keeps
    /// its own. One from before regions were data gets the four Pynumbra.
    #[serde(default = "legacy_regions")]
    pub regions: Vec<Region>,
    /// The live head of each faction that has one: the holder of its head
    /// role. Kept apart from [`World::role_holders`] so that saves from
    /// before roles keep loading; [`World::holders`] reads both.
    #[serde(default)]
    pub heads: BTreeMap<FactionId, PersonId>,
    /// Who holds each role other than the head role, by faction and role.
    /// A unique role holds one person at most.
    #[serde(default)]
    pub role_holders: BTreeMap<FactionId, BTreeMap<RoleId, Vec<PersonId>>>,
    /// Every crime recorded, open or resolved, in the order recorded.
    #[serde(default)]
    pub crimes: Vec<CrimeRecord>,
    /// The kinds of crime this world knows.
    #[serde(default = "default_crime_kinds")]
    pub crime_kinds: Vec<CrimeKind>,
    /// Lines any NPC can be offered, when the bucket the line needs is open.
    #[serde(default)]
    pub dialogue: Vec<DialogueLine>,
    /// The NPC the player is talking to. While it is `Some`, the world waits
    /// for something to be said or for the conversation to end.
    #[serde(default)]
    pub conversation: Option<PersonId>,
    /// The key of the node of the person's dialogue tree the conversation is
    /// at. `None` when there is no conversation. A save from before every NPC
    /// had a tree may hold `None` mid-conversation, which reads as
    /// [`DEFAULT_START`]. Cleared whenever `conversation` is.
    #[serde(default)]
    pub conversation_node: Option<String>,
    /// The hub node the player last chose a topic at, which a choice
    /// leading to [`BACK`] returns to. Cleared with `conversation`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_hub: Option<String>,
    /// The quests the world knows, from `data/quests/`, in file-name order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quests: Vec<QuestDef>,
    /// Where each started quest stands, by quest key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quest_states: BTreeMap<String, QuestState>,
    /// The topics attached to each person, in the order attached.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub topics: BTreeMap<PersonId, Vec<String>>,
    /// True while a command is being applied, so that the advances it makes
    /// leave quests to the check at its end. Never saved.
    #[serde(skip)]
    pub(crate) in_command: bool,
    /// Tonight's constellations. Drawn from the game's seed when the world is
    /// made, and turned to the next night each noon by [`World::advance`].
    #[serde(default)]
    pub sky: Sky,
    /// Named marks the story has set. Dialogue conditions read them and
    /// dialogue actions set and clear them.
    #[serde(default)]
    pub flags: BTreeSet<String>,
    /// What the player knows: the crossings they have discovered and the
    /// map cells they have explored. Changed only by a reveal
    /// ([`crate::knowledge`]).
    #[serde(default)]
    pub known: PlayerKnowledge,
    /// The crossings on the roads ([`crate::crossing`]).
    #[serde(default)]
    pub crossings: Vec<Crossing>,
    /// Every change of a crossing's state, in order, with its minute.
    /// NPC trips read it to replan ([`crate::trip`]).
    #[serde(default)]
    pub crossing_log: Vec<CrossingChange>,
    /// DEBUG: a sky the debug menu pinned in place of the drawn weather
    /// ([`crate::DebugCommand::SetWeather`]). `None` in play.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather_override: Option<crate::weather::SkyState>,
}

impl World {
    /// The seed the world was made from. Combat and encounter draws are
    /// keyed from it, never from [`World::rng`].
    pub fn game_seed(&self) -> u64 {
        self.game_seed
            .unwrap_or_else(|| self.rng.clone().next_u64())
    }

    /// Takes the next fight id and returns it with the fight's seed,
    /// `derive(game_seed, DOMAIN_FIGHT, [id])`.
    pub fn open_fight_seed(&mut self) -> (u32, u64) {
        let id = self.next_fight_id;
        self.next_fight_id = self.next_fight_id.wrapping_add(1);
        let seed = crate::rng::derive(self.game_seed(), crate::rng::DOMAIN_FIGHT, &[u64::from(id)]);
        (id, seed)
    }

    pub fn place(&self, id: PlaceId) -> Option<&Place> {
        self.places.get(id.index())
    }

    pub fn person(&self, id: PersonId) -> Option<&Person> {
        self.people.get(id.index())
    }

    /// The name of a place, or a placeholder if the ID is not in the table.
    pub fn place_name(&self, id: PlaceId) -> &str {
        self.place(id)
            .map_or("an unknown place", |p| p.name.as_str())
    }

    /// The region with this key, if the world has it.
    pub fn region(&self, key: &RegionId) -> Option<&Region> {
        self.regions.iter().find(|r| &r.key == key)
    }

    /// The moment the world's clock shows (Pixel Vista spec §4.1).
    pub fn world_time(&self) -> crate::sun::WorldTime {
        crate::sun::WorldTime::new(self.date, self.hour, self.minute)
    }

    /// The latitude the party's sun is worked out at. With the map's
    /// positions set ([`World::set_map_layout`]) it follows the party's
    /// place on the map, smoothly along a road
    /// ([`crate::sun::latitude_at_map_y`]); otherwise that of the region of
    /// the place the party is at, or [`crate::sun::DEFAULT_LATITUDE_MDEG`]
    /// where it has none.
    pub fn party_latitude(&self) -> i32 {
        if let Some(latitude) = self.party_map_latitude() {
            return latitude;
        }
        self.party_region()
            .map_or(crate::sun::DEFAULT_LATITUDE_MDEG, |r| r.latitude())
    }

    /// Sets each road's biomes along its line, for the encounter tables.
    pub fn set_road_biomes(&mut self, biomes: crate::encounter::RoadBiomes) {
        self.road_biomes = biomes;
    }

    /// Sets the biome map, for the encounter tables off the road.
    pub fn set_field_biomes(&mut self, biomes: crate::encounter::FieldBiomes) {
        self.field_biomes = Some(std::sync::Arc::new(biomes));
    }

    /// The biome under the party when it is off the road and the biome map
    /// is set.
    pub fn off_road_biome(&self) -> Option<&str> {
        let off = self.off_road.as_ref()?;
        self.field_biomes.as_ref()?.biome_at(off.cell)
    }

    /// The biome the party is walking through on the road from `from` to
    /// `to`, when it is on that road and the road has a biome profile.
    pub fn journey_biome(&self, from: PlaceId, to: PlaceId) -> Option<&str> {
        let journey = self.journey.as_ref()?;
        let same_road =
            (journey.from, journey.to) == (from, to) || (journey.from, journey.to) == (to, from);
        if !same_road {
            return None;
        }
        let key = |id: PlaceId| self.place(id).map(|p| p.key.clone());
        let (a, b) = (key(journey.from)?, key(journey.to)?);
        let (profile, reversed) = match self.road_biomes.get(&(a.clone(), b.clone())) {
            Some(profile) => (profile, false),
            None => (self.road_biomes.get(&(b, a))?, true),
        };
        let steps = profile.len();
        if steps == 0 {
            return None;
        }
        let length = u64::from(journey.length.walk_minutes()).max(1);
        let walked = u64::from(journey.walked.walk_minutes()).min(length);
        let mut index = ((walked * steps as u64) / length).min(steps as u64 - 1) as usize;
        if reversed {
            index = steps - 1 - index;
        }
        profile[index].as_deref()
    }

    /// Sets where the places sit on the strategic map, for the sun.
    pub fn set_map_layout(&mut self, layout: &crate::layout::MapLayout) {
        self.map_positions = layout.entries().clone();
    }

    /// The party's latitude from the map's positions: at its place, or on a
    /// road part way from one end to the other by the distance walked.
    /// `None` without the reference place or the party's place on the map.
    fn party_map_latitude(&self) -> Option<i32> {
        let reference = self.map_positions.get(crate::sun::LATITUDE_REFERENCE)?.1;
        let y_of = |id: PlaceId| {
            self.place(id)
                .and_then(|place| self.map_positions.get(&place.key))
                .map(|&(_, y)| i64::from(y))
        };
        let y = match &self.journey {
            Some(journey) => {
                let (from, to) = (y_of(journey.from)?, y_of(journey.to)?);
                let length = i64::from(journey.length.walk_minutes()).max(1);
                let walked = i64::from(journey.walked.walk_minutes()).min(length);
                from + (to - from) * walked / length
            }
            None => y_of(self.party_at)?,
        };
        Some(crate::sun::latitude_at_map_y(y, reference))
    }

    /// The region of the place the party is at, if it has one in the
    /// table: the region that owns the party's sun (spec §4.1).
    pub fn party_region(&self) -> Option<&Region> {
        self.place(self.party_at)
            .and_then(|place| place.region.as_ref())
            .and_then(|key| self.region(key))
    }

    /// The weather where the party is (Pixel Vista spec §6; visual only but
    /// for [`World::wraiths_abroad`], D4): its region's climate from `climates`, at the clock's hour.
    /// `None` when `climates` lacks that climate.
    pub fn party_weather(
        &self,
        climates: &crate::weather::Climates,
    ) -> Option<crate::weather::Weather> {
        let region = self.party_region();
        let key = region.map_or(crate::weather::DEFAULT_CLIMATE, |r| r.climate());
        let climate = climates.climate(key)?;
        let place = region.map_or("", |r| r.key.key());
        let mut weather = crate::weather::weather_at(
            self.game_seed(),
            climate,
            place,
            crate::weather::absolute_hour(self.world_time()),
        );
        if let Some(sky) = self.weather_override {
            weather.sky = sky;
            weather.visibility = sky.visibility();
        }
        Some(weather)
    }

    /// True when the sun is up where the party is (spec D3): plain wraiths
    /// withdraw from a fight then (Fauna 6.8). Read at the start of each
    /// round, at the world clock's whole minute.
    pub fn is_daylight(&self) -> bool {
        crate::sun::is_daylight(self.world_time(), self.party_latitude())
    }

    /// True while the mountain wraiths may walk where the party is: at night,
    /// in fog (Fauna 6.8; Casimir, 21 Dec 2026).
    pub fn wraiths_abroad(&self) -> bool {
        !self.is_daylight()
            && self
                .party_weather(crate::weather::climates())
                .is_some_and(|w| w.sky == crate::weather::SkyState::Fog)
    }

    /// The name of the region a place is in, or `None` when the place has no
    /// region or is not in the table.
    pub fn region_name_of(&self, place: PlaceId) -> Option<&str> {
        let key = self.place(place)?.region.as_ref()?;
        self.region(key).map(|r| r.name.as_str())
    }

    /// Finds a place by its key or its name, ignoring case.
    pub fn find_place(&self, text: &str) -> Option<PlaceId> {
        let wanted = text.trim().to_lowercase();
        self.places
            .iter()
            .position(|p| p.key.to_lowercase() == wanted || p.name.to_lowercase() == wanted)
            .map(|i| PlaceId(i as u32))
    }

    pub fn road_between(&self, x: PlaceId, y: PlaceId) -> Option<&Road> {
        self.roads.iter().find(|r| r.joins(x, y))
    }

    /// The places one road away from `from`, each with the road that leads there.
    pub fn neighbours(&self, from: PlaceId) -> Vec<(PlaceId, &Road)> {
        self.roads
            .iter()
            .filter_map(|r| r.other_end(from).map(|to| (to, r)))
            .collect()
    }

    /// Every way from `from` to `to` that never passes the same place twice,
    /// found by a depth-first search. Quickest first, then shortest, then
    /// fewest stops; ties keep the order the search found them in.
    ///
    /// The number of ways grows quickly on a map with many loops, so this is
    /// meant for maps the size of a region, not a continent.
    pub fn routes_between(&self, from: PlaceId, to: PlaceId) -> Vec<Itinerary> {
        if from == to || self.place(from).is_none() || self.place(to).is_none() {
            return Vec::new();
        }
        let mut visited = vec![false; self.places.len()];
        let mut path = Vec::new();
        let mut found = Vec::new();
        self.search(from, to, &mut visited, &mut path, &mut found);

        let mut routes: Vec<Itinerary> = found
            .into_iter()
            .map(|stops| {
                let (mut length, mut time) = (Distance::ZERO, GameMinutes::ZERO);
                let mut at = from;
                for &next in &stops {
                    let road = self.road_between(at, next).expect("the search walks roads");
                    length += road.length;
                    time += road.time_by(self.travel_mode);
                    at = next;
                }
                Itinerary {
                    stops,
                    length,
                    time,
                }
            })
            .collect();
        routes.sort_by_key(|r| (r.time, r.length, r.stops.len()));
        routes
    }

    /// The single quickest route from `from` to `to` (breaking ties by
    /// shortest length, fewest stops, and lowest place index), found by
    /// Dijkstra in polynomial time.
    pub fn shortest_route(&self, from: PlaceId, to: PlaceId) -> Option<Itinerary> {
        if from == to || self.place(from).is_none() || self.place(to).is_none() {
            return None;
        }
        let count = self.places.len();
        let mut best: Vec<Option<(GameMinutes, Distance, usize)>> = vec![None; count];
        let mut parent: Vec<Option<PlaceId>> = vec![None; count];
        let mut settled = vec![false; count];
        best[from.index()] = Some((GameMinutes::ZERO, Distance::ZERO, 0));

        loop {
            let next = (0..count)
                .filter(|&i| !settled[i])
                .filter_map(|i| best[i].map(|cost| (cost, i)))
                .min();
            let Some(((time, length, stops), i)) = next else {
                break;
            };
            settled[i] = true;
            let here = PlaceId(i as u32);
            if here == to {
                let mut path = vec![to];
                let mut at = to;
                while let Some(prev) = parent[at.index()] {
                    if prev == from {
                        break;
                    }
                    path.push(prev);
                    at = prev;
                }
                path.reverse();
                return Some(Itinerary {
                    stops: path,
                    length,
                    time,
                });
            }
            for (nbr, road) in self.neighbours(here) {
                if settled[nbr.index()] {
                    continue;
                }
                let candidate = (
                    time + road.time_by(self.travel_mode),
                    length + road.length,
                    stops + 1,
                );
                let better = best[nbr.index()].is_none_or(|old| candidate < old);
                if better {
                    best[nbr.index()] = Some(candidate);
                    parent[nbr.index()] = Some(here);
                }
            }
        }
        None
    }

    /// One step of the depth-first search behind [`World::routes_between`].
    fn search(
        &self,
        at: PlaceId,
        to: PlaceId,
        visited: &mut [bool],
        path: &mut Vec<PlaceId>,
        found: &mut Vec<Vec<PlaceId>>,
    ) {
        if at == to {
            found.push(path.clone());
            return;
        }
        visited[at.index()] = true;
        for (next, _) in self.neighbours(at) {
            if !visited[next.index()] {
                path.push(next);
                self.search(next, to, visited, path, found);
                path.pop();
            }
        }
        visited[at.index()] = false;
    }

    /// Every place the party could walk to from `from` by any chain of roads,
    /// with the shortest route to each. Nearest first; `from` is left out.
    pub fn reachable(&self, from: PlaceId) -> Vec<Route> {
        // Dijkstra's shortest paths. The map is small, so a plain scan for the
        // nearest unsettled place is enough and keeps the order deterministic.
        let count = self.places.len();
        let mut best: Vec<Option<Route>> = vec![None; count];
        let mut settled = vec![false; count];
        if from.index() >= count {
            return Vec::new();
        }
        best[from.index()] = Some(Route {
            to: from,
            length: Distance::ZERO,
            time: GameMinutes::ZERO,
            roads: 0,
            first_step: from,
        });

        loop {
            let next = (0..count)
                .filter(|&i| !settled[i])
                .filter_map(|i| best[i].map(|r| (r.length, r.roads, i)))
                .min();
            let Some((_, _, i)) = next else { break };
            settled[i] = true;
            let here = best[i].expect("a settled place has a route");

            for (to, road) in self.neighbours(PlaceId(i as u32)) {
                let candidate = Route {
                    to,
                    length: here.length + road.length,
                    time: here.time + road.time_by(self.travel_mode),
                    roads: here.roads + 1,
                    first_step: if here.roads == 0 { to } else { here.first_step },
                };
                let better = best[to.index()].is_none_or(|old| {
                    (candidate.length, candidate.roads) < (old.length, old.roads)
                });
                if !settled[to.index()] && better {
                    best[to.index()] = Some(candidate);
                }
            }
        }

        let mut routes: Vec<Route> = best
            .into_iter()
            .flatten()
            .filter(|r| r.to != from)
            .collect();
        routes.sort_by(|x, y| {
            (x.length, x.roads, self.place_name(x.to)).cmp(&(
                y.length,
                y.roads,
                self.place_name(y.to),
            ))
        });
        routes
    }

    /// The people travelling with the party.
    pub fn party(&self) -> impl Iterator<Item = &Person> {
        self.people.iter().filter(|p| p.in_party)
    }

    /// The player, the person whose sheet says they are the player.
    pub fn player(&self) -> Option<&Person> {
        self.people.iter().find(|person| person.is_player())
    }

    /// The player's id, if the world has a player.
    pub fn player_id(&self) -> Option<PersonId> {
        self.people
            .iter()
            .position(|person| person.is_player())
            .map(|index| PersonId(index as u32))
    }

    /// NPCs whose sheet marks them as followers.
    pub fn followers(&self) -> impl Iterator<Item = &Person> {
        self.people.iter().filter(|person| person.is_follower())
    }

    /// Where `id` is now, as a place and an optional site. See
    /// [`World::current_site_of`].
    pub fn current_site(&self, id: PersonId) -> Option<(PlaceId, Option<SiteId>)> {
        self.current_site_of(self.person(id)?)
    }

    /// Where a person is now: where their schedule puts them at the current
    /// hour, or their stored post when the schedule is empty. Party members
    /// are with the party. A dismissed follower stays where they were
    /// dismissed until their schedule's span next changes. `None` while the
    /// schedule has them on the road, between places.
    ///
    /// This is what who is nearby, who can be talked to and who offers to
    /// join read, so an NPC is found where their schedule says.
    pub fn current_site_of(&self, person: &Person) -> Option<(PlaceId, Option<SiteId>)> {
        self.site_at_minute(person, self.absolute_minute())
    }

    /// Where a person is at the start of `absolute_hour`, by the rule of
    /// [`World::current_site_of`].
    pub(crate) fn site_at_hour(
        &self,
        person: &Person,
        absolute_hour: u64,
    ) -> Option<(PlaceId, Option<SiteId>)> {
        self.site_at_minute(person, absolute_hour * 60)
    }

    /// Where a person is at `minute`, counted from minute 0 of year 0, by the
    /// rule of [`World::current_site_of`]. A trip a crossing change altered
    /// puts them where it has them ([`crate::trip`]).
    pub(crate) fn site_at_minute(
        &self,
        person: &Person,
        minute: u64,
    ) -> Option<(PlaceId, Option<SiteId>)> {
        let absolute_hour = minute / 60;
        if person.in_party {
            return Some((person.at, person.site));
        }
        if let Some(position) = self.homeward_position(person, minute) {
            return position.site();
        }
        if let Some(stay) = person.stay {
            if absolute_hour < stay.until_hour {
                return Some((stay.place, stay.site));
            }
        }
        if let Some(position) = self.detour_position(person, minute) {
            return position.site();
        }
        match person.schedule.at(absolute_hour) {
            Some(whereabouts) if whereabouts.on_the_road.is_some() => None,
            Some(whereabouts) => Some((whereabouts.place, whereabouts.site)),
            None => Some((person.at, person.site)),
        }
    }

    /// Where an NPC stands on the town grid of the place they are in, in
    /// sixteenths of a cell: along their walk, or else on the cell of the
    /// site [`World::current_site`] puts them at. `None` in a place with no
    /// grid, away from any site, and on the road.
    pub fn npc_pos(&self, id: PersonId) -> Option<CellPos> {
        if let Some(walk) = self.npc_walks.get(&id) {
            return Some(walk.position());
        }
        let (place, site) = self.current_site(id)?;
        self.place(place)?.site_cell(site?).map(CellPos::at_cell)
    }

    /// The cell an NPC stands on. See [`World::npc_pos`].
    pub fn npc_cell(&self, id: PersonId) -> Option<(u32, u32)> {
        self.npc_pos(id).map(CellPos::cell)
    }

    /// The people where the party stands who could be recruited into it.
    pub fn recruit_offers(&self) -> Vec<PersonId> {
        self.people
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.recruitable
                    && !p.in_party
                    && self
                        .current_site_of(p)
                        .is_some_and(|(place, _)| place == self.party_at)
            })
            .map(|(i, _)| PersonId(i as u32))
            .collect()
    }

    /// The grid cell the party stands on, in a place with a grid. A save from
    /// before positions falls back to the cell of the site the party is at.
    pub fn party_cell(&self) -> Option<(u32, u32)> {
        if let Some(pos) = self.party_pos {
            return Some(pos.cell());
        }
        self.place(self.party_at)?.site_cell(self.party_site?)
    }

    /// The NPCs where the player stands, followers included, in the order of
    /// the people table. Someone without a sheet is cast only and is left out.
    ///
    /// In a place with a grid, the people standing within
    /// [`INTERACTION_RANGE`] cells of the party (counting a diagonal as one),
    /// by [`World::npc_cell`], are nearby. Someone still walking over to
    /// their new site is near only once they are close. In a place with
    /// sites but no grid, only the people at the site the party stands at
    /// are: a warden at the gate is not near someone in the palace.
    /// Followers travel with the party, so they are nearby everywhere. A
    /// place with no sites has everyone there nearby.
    pub fn nearby_npcs(&self) -> Vec<PersonId> {
        // With no player there is no one to be near.
        if self.player().is_none() {
            return Vec::new();
        }
        if self.journey.is_some() {
            return self
                .people
                .iter()
                .enumerate()
                .filter(|(_, person)| {
                    person.in_party
                        && !person.dead
                        && person
                            .sheet
                            .as_ref()
                            .is_some_and(|sheet| !sheet.role.is_player())
                })
                .map(|(i, _)| PersonId(i as u32))
                .collect();
        }
        // Where the party is, as travel, walking, sleep and camp read it.
        let here = self.party_at;
        let place = self.place(here);
        let sited = place.is_some_and(|place| !place.sites.is_empty());
        let standing = self.party_site;
        let party_cell = place
            .filter(|place| place.grid.is_some())
            .and(self.party_cell());
        let near = |id: PersonId, site: Option<SiteId>| match party_cell {
            Some((px, py)) => self
                .npc_cell(id)
                .is_some_and(|(x, y)| x.abs_diff(px).max(y.abs_diff(py)) <= INTERACTION_RANGE),
            None => site == standing,
        };
        self.people
            .iter()
            .enumerate()
            .filter(|(i, person)| {
                let Some((place, site)) = self.current_site_of(person) else {
                    return false;
                };
                place == here
                    && !person.dead
                    && person
                        .sheet
                        .as_ref()
                        .is_some_and(|sheet| !sheet.role.is_player())
                    && (!sited || person.in_party || near(PersonId(*i as u32), site))
            })
            .map(|(i, _)| PersonId(i as u32))
            .collect()
    }

    /// Where an NPC stands toward the player: their attitude, their primary
    /// faction's hostility index toward the player, and the friendliness of
    /// the two. `None` for the player and for someone without a sheet.
    pub fn standing(&self, id: PersonId) -> Option<Standing> {
        let sheet = self.person(id)?.sheet.as_ref()?;
        let attitude = sheet.role.attitude()?;
        let hostility = self.hostility_toward(&sheet.primary, &FactionId::PLAYER);
        Some(Standing::new(attitude, hostility, sheet.role.is_follower()))
    }

    /// The tree the person talks through: their own, or else the
    /// [`default_tree`] of the general lines and their own flat lines.
    /// `None` for someone who isn't in the world.
    pub fn tree_of(&self, id: PersonId) -> Option<DialogueTree> {
        let person = self.person(id)?;
        Some(match &person.tree {
            Some(tree) => tree.clone(),
            None => {
                let lines: Vec<DialogueLine> = self
                    .dialogue
                    .iter()
                    .chain(&person.dialogue)
                    .cloned()
                    .collect();
                default_tree(&lines)
            }
        })
    }

    /// The key of the node the conversation is at.
    pub(crate) fn current_node_key(&self) -> &str {
        self.conversation_node.as_deref().unwrap_or(DEFAULT_START)
    }

    /// The choices of the person's dialogue tree on offer now: those at the
    /// current node whose condition holds and whose item gifts and takings
    /// can be paid. Outside a conversation with them, the choices at the node
    /// a conversation would open at now, or none if no entry holds.
    pub(crate) fn offered_choices(&self, id: PersonId) -> Vec<Choice> {
        self.offered(id).into_iter().map(|o| o.choice).collect()
    }

    /// As [`World::offered_choices`], with the topic each choice came from:
    /// the node's own choices first, then, at a hub, the attached topics
    /// placed there, in the order attached.
    pub(crate) fn offered(&self, id: PersonId) -> Vec<Offered> {
        let key = if self.conversation == Some(id) {
            Some(self.current_node_key().to_string())
        } else {
            self.opening_of(id).map(|(key, _)| key)
        };
        let Some(key) = key else {
            return Vec::new();
        };
        let Some(node) = self.node_of(id, &key) else {
            return Vec::new();
        };
        let usable =
            |choice: &Choice| choice.when.holds(self, id) && self.can_pay(id, &choice.actions);
        let here = key.split_once('/').map(|(quest, _)| quest);
        let mut out: Vec<Offered> = node
            .choices
            .iter()
            .filter(|choice| usable(choice))
            .map(|choice| Offered {
                choice: qualified(choice.clone(), here),
                topic: None,
            })
            .collect();
        if self.is_hub(id, &key) {
            for (topic_id, topic) in self.topics_of(id) {
                let placed = match &topic.at {
                    TopicPlace::Hubs => true,
                    TopicPlace::Node(at) => at == &key,
                    TopicPlace::Opening => false,
                };
                if placed && usable(&topic.choice) {
                    let quest = topic_id.split_once('/').map(|(quest, _)| quest);
                    out.push(Offered {
                        choice: qualified(topic.choice, quest),
                        topic: Some(topic_id),
                    });
                }
            }
        }
        out
    }

    /// The node with this key in the person's conversation: a node of their
    /// tree, or `quest/node` of a quest's dialogue for them.
    pub fn node_of(&self, id: PersonId, key: &str) -> Option<Node> {
        match key.split_once('/') {
            Some((quest, node)) => {
                let person = self.person(id)?;
                self.quest(quest)?
                    .dialogue_for(&person.key)?
                    .node(node)
                    .cloned()
            }
            None => self.tree_of(id)?.node(key).cloned(),
        }
    }

    /// True when topics are offered at the node: a node of the person's own
    /// tree marked as a hub, or one an entry opens at.
    pub fn is_hub(&self, id: PersonId, key: &str) -> bool {
        if key.contains('/') {
            return false;
        }
        let Some(tree) = self.tree_of(id) else {
            return false;
        };
        tree.node(key).is_some_and(|n| n.hub) || tree.entries.iter().any(|e| e.node == key)
    }

    /// Where a conversation with the person would open now: the `next` node
    /// of the latest attached opening topic whose condition holds, or else
    /// the node of the first entry of their tree that holds. The topic, with
    /// its id, comes back when one opens it.
    pub(crate) fn opening_of(&self, id: PersonId) -> Option<(String, Option<(String, Topic)>)> {
        let openings = self
            .topics_of(id)
            .into_iter()
            .rev()
            .filter(|(_, t)| t.at == TopicPlace::Opening && t.choice.when.holds(self, id));
        for (topic_id, topic) in openings {
            let quest = topic_id.split_once('/').map(|(quest, _)| quest);
            let next = qualified(topic.choice.clone(), quest).next;
            if let Some(next) = next.filter(|n| n != BACK) {
                if self.node_of(id, &next).is_some() {
                    return Some((next, Some((topic_id, topic))));
                }
            }
        }
        let tree = self.tree_of(id)?;
        tree.entries
            .iter()
            .find(|entry| entry.when.holds(self, id))
            .map(|entry| (entry.node.clone(), None))
    }

    /// Whether the `GiveItem` and `TakeItem` actions together find enough of
    /// each item in the pack it comes from.
    fn can_pay(&self, npc: PersonId, actions: &[Action]) -> bool {
        let player = self.player().and_then(|p| p.sheet.as_ref());
        let npc = self.person(npc).and_then(|p| p.sheet.as_ref());
        let held = |sheet: Option<&Character>, name: &str| -> u32 {
            sheet.map_or(0, |sheet| {
                sheet
                    .inventory
                    .iter()
                    .filter(|item| item.name == name)
                    .fold(0u32, |sum, item| sum.saturating_add(item.count))
            })
        };
        // Total what the whole choice asks of each pack, so two small gifts
        // of one item are not each judged on their own.
        let mut from_npc: Vec<(&str, u32)> = Vec::new();
        let mut from_player: Vec<(&str, u32)> = Vec::new();
        for action in actions {
            let (needs, item, count) = match action {
                Action::GiveItem { item, count } => (&mut from_npc, item, *count),
                Action::TakeItem { item, count } => (&mut from_player, item, *count),
                _ => continue,
            };
            match needs.iter_mut().find(|(name, _)| name == item) {
                Some((_, total)) => *total = total.saturating_add(count),
                None => needs.push((item, count)),
            }
        }
        from_npc
            .iter()
            .all(|(name, total)| held(npc, name) >= *total)
            && from_player
                .iter()
                .all(|(name, total)| held(player, name) >= *total)
    }

    /// What the NPC says now: the line of the current node of their tree.
    /// `None` when no one is talking or the line is blank.
    pub fn npc_line(&self) -> Option<String> {
        let id = self.conversation?;
        let line = self.node_of(id, self.current_node_key())?.line;
        (!line.trim().is_empty()).then_some(line)
    }

    /// What the player can say to an NPC right now: the choices on offer at
    /// the current node of their tree, in order. A choice gated on one bucket
    /// alone, as every line of a default tree is, is labelled with that
    /// bucket's name. Any other has a blank label.
    pub fn dialogue_options(&self, id: PersonId) -> Vec<DialogueOption> {
        if self.standing(id).is_none() {
            return Vec::new();
        }
        self.offered_choices(id)
            .into_iter()
            .map(|choice| DialogueOption {
                label: match choice.when {
                    Condition::Bucket(bucket) => bucket.name(),
                    _ => String::new(),
                },
                text: choice.text,
            })
            .collect()
    }

    /// The people at a place who are not in the party, where their schedules
    /// put them now.
    pub fn residents(&self, at: PlaceId) -> impl Iterator<Item = &Person> {
        self.people.iter().filter(move |p| {
            !p.in_party
                && !p.dead
                && self
                    .current_site_of(p)
                    .is_some_and(|(place, _)| place == at)
        })
    }

    /// Writes the whole world as text, for saving.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }

    /// Reads a world written by [`World::to_ron`].
    pub fn from_ron(text: &str) -> Result<World, String> {
        let mut world: World = ron::from_str(text).map_err(|e| e.to_string())?;
        world.settle_after_reading();
        Ok(world)
    }

    /// Brings a world just read from text up to date: the clock folded into
    /// range, a sky for a save from before there was one, and followers given
    /// the player's faction.
    pub(crate) fn settle_after_reading(&mut self) {
        self.settle_clock();
        if self.sky.is_empty() {
            // A save from before the sky existed has no seed left to read, so
            // the sky is seeded from where the world's stream stands.
            self.sky = Sky::new(self.rng.clone().next_u64());
        }
        if self.game_seed.is_none() {
            // A save from before the game seed was kept: derive one once from
            // where the stream stands. It is saved from now on, so later
            // loads keep the same one.
            self.game_seed = Some(self.rng.clone().next_u64());
        }
        self.grant_follower_factions();
    }

    /// Folds extra hours and minutes into the date, so the clock stays at
    /// hour 0–23 and minute 0–59.
    fn settle_clock(&mut self) {
        let total = u64::from(self.hour) * u64::from(MINUTES_PER_HOUR) + u64::from(self.minute);
        let day = u64::from(MINUTES_PER_DAY);
        let days = (total / day) as u32;
        let rest = total % day;
        self.hour = (rest / u64::from(MINUTES_PER_HOUR)) as u32;
        self.minute = (rest % u64::from(MINUTES_PER_HOUR)) as u32;
        if days > 0 {
            self.date = self.date.plus_days(days);
        }
    }

    /// Minutes from now until the next midnight. At midnight itself this is
    /// a full day, so a check never lands on a zero-length step.
    pub(crate) fn minutes_until_midnight(&self) -> u32 {
        let now = self
            .hour
            .saturating_mul(MINUTES_PER_HOUR)
            .saturating_add(self.minute);
        MINUTES_PER_DAY.saturating_sub(now).max(1)
    }

    /// Hours from hour 0 of year 0 to the current date and hour.
    ///
    /// The minute within the hour is ignored. Schedule lookup uses this and
    /// does not tick any NPC.
    pub fn absolute_hour(&self) -> u64 {
        let days =
            u64::from(self.date.year) * u64::from(DAYS_PER_YEAR) + u64::from(self.date.day_of_year);
        days * u64::from(HOURS_PER_DAY) + u64::from(self.hour)
    }

    /// Where `id`'s schedule puts them at the current hour.
    ///
    /// `None` for an unknown person and for a person with an empty schedule.
    /// The result is [`Schedule::at`] on that one schedule, so other people
    /// are not visited and nobody is moved.
    pub fn whereabouts(&self, id: PersonId) -> Option<Whereabouts> {
        self.person(id)?.schedule.at(self.absolute_hour())
    }

    /// How hostile `from` is toward `toward` at this moment: the table
    /// value less the grievance crimes have left, from `from`'s own books,
    /// from the factions below it and from those above it
    /// ([`crate::crime`]). The table value alone is
    /// [`World::base_hostility_toward`].
    pub fn hostility_toward(&self, from: &FactionId, toward: &FactionId) -> u32 {
        let table = self.hostility.get(from, toward);
        if from == toward || self.crimes.is_empty() {
            return table;
        }
        crate::crime::effective(
            table,
            self.grievance_up(from, toward),
            self.grievance_down(from, toward),
        )
    }

    /// The faction with this key, if the world has one.
    pub fn faction(&self, id: &FactionId) -> Option<&Faction> {
        self.factions.iter().find(|faction| &faction.id == id)
    }

    /// The person who heads the faction, if it has one.
    pub fn head_of(&self, faction: &FactionId) -> Option<PersonId> {
        self.heads.get(faction).copied()
    }

    /// The faction's name, or its key if the world doesn't know it.
    pub fn faction_name(&self, id: &FactionId) -> String {
        self.faction(id)
            .map_or_else(|| id.key().to_string(), |faction| faction.name.clone())
    }

    /// True when the player can potentially join this faction. False for a
    /// faction the world doesn't know.
    pub fn joinable(&self, id: &FactionId) -> bool {
        self.faction(id).is_some_and(|faction| faction.joinable)
    }

    /// Gives every follower the Player faction, if they do not already have it.
    pub fn grant_follower_factions(&mut self) {
        for person in &mut self.people {
            if let Some(sheet) = &mut person.sheet {
                sheet.adopt_player_faction();
            }
        }
    }
}
