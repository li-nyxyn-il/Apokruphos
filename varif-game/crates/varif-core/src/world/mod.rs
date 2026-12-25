//! The state of the world: tables of places, roads and people, plus the party.

use crate::calendar::{Date, DAYS_PER_YEAR, HOURS_PER_DAY, MINUTES_PER_DAY, MINUTES_PER_HOUR};
use crate::character::{drop_repeated_tongues, Character, ItemType, Role, Tongue};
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
use crate::favor::{Doubt, Favor};
use crate::ids::{PersonId, PlaceId, SiteId};
use crate::knowledge::PlayerKnowledge;
use crate::library::Library;
use crate::mythos::Tale;
use crate::npc::{Bucket, DialogueLine, Standing};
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

mod people;
mod routes;
pub use people::*;
pub use routes::*;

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
    /// The tongues the nedia teaches ([`crate::tongues`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tongues: Vec<Tongue>,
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

fn is_zero(n: &u32) -> bool {
    *n == 0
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
    /// Where it left the road. `None` in a save from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stepped_off: Option<crate::space::WorldCell>,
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
    /// The day the journey started. `None` before it does, and in a save
    /// from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_on: Option<Date>,
    /// How the Pylgrym died, once they have ([`crate::ending`]). Nothing
    /// changes the world after that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallen: Option<crate::ending::Fallen>,
    /// The party held captive, while it is ([`crate::captivity`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captivity: Option<crate::captivity::Captivity>,
    /// The guards at a gate who have stopped the party, while they do
    /// ([`crate::law`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<crate::law::Stop>,
    /// Chosen when a new game starts: robbers and guards may kill those they
    /// beat, the Pylgrym too. Off, and in every save from before it, they
    /// never do.
    #[serde(default, skip_serializing_if = "is_false")]
    pub perilous_roads: bool,
    /// The robbers of each road that has had any ([`crate::robbers`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<crate::robbers::Band>,
    /// The dead nobody has laid to rest, and the urns the party carries
    /// ([`crate::burial`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<crate::burial::Body>,
    /// The graves, pyres and tombs the player left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<crate::burial::Mark>,
    /// The robbers who have stopped the party, while they do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holdup: Option<crate::robbers::Holdup>,
    /// One of the company who waits for the player's answer, or someone who
    /// left it ([`crate::staying`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<crate::staying::Asking>,
    /// What the player owes for ransoms others paid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub debts: Vec<crate::captivity::Debt>,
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
    /// Every animal somebody owns, the dead ones too, in the order they were
    /// got ([`crate::mob::Animal`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animals: Vec<crate::mob::Animal>,
    /// False only in a save from before animals had owners, whose party is
    /// given the horses it was riding, once, as it is read.
    #[serde(default)]
    pub(crate) animals_owned: bool,
    /// The party's wagons ([`crate::stable`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wagons: Vec<crate::stable::Wagon>,
    /// False only in a save from before riding took horses and a caravan a
    /// wagon, whose party is given what it was travelling with, once.
    #[serde(default)]
    pub(crate) means_owned: bool,
    /// Each party member's horse in a save from before animals had owners.
    /// Empty from then on.
    #[serde(default, rename = "horses", skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) old_horses: BTreeMap<PersonId, crate::mob::Condition>,
    /// What each merchant had after their last deal ([`crate::trade`]).
    /// Someone not here has a full stall.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stalls: BTreeMap<PersonId, crate::trade::Stall>,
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
    /// Quarter-seconds walked in a town toward the next whole minute
    /// ([`crate::Command::StepInTown`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub town_carry: u32,
    /// The walk across the town grid in progress, if any. Time moves the
    /// party along it; see [`World::advance`].
    #[serde(default)]
    pub town_walk: Option<TownWalk>,
    /// The NPCs walking across a town grid to the site their schedule moved
    /// them to, and how far along they are. See [`World::npc_pos`].
    #[serde(default)]
    pub npc_walks: BTreeMap<PersonId, TownWalk>,
    /// Seconds people have idled through ([`crate::idle`]).
    #[serde(default)]
    pub idle_clock: u64,
    /// Where people last stood still, for those who set out from there.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub npc_stood: BTreeMap<PersonId, crate::idle::Stood>,
    /// True while the party steps over the ground ([`crate::Bubble::step`]),
    /// when the minutes it spends do not move other people. Never saved.
    #[serde(skip)]
    pub(crate) stepping: bool,
    /// True while a camp is pitched. Making camp does not pass the night, and
    /// the party must pack the camp up before it can travel.
    pub camped: bool,
    /// Where everything in the camp stands, when it was pitched on ground
    /// that could be read ([`crate::camp_ground`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camp: Option<crate::camp_ground::CampLayout>,
    /// The camp that stands while the player is away from it, or the company
    /// waiting for them ([`crate::standing_camp`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing_camp: Option<crate::standing_camp::StandingCamp>,
    /// Who the player put in charge of the camp while they are away
    /// ([`World::who_minds_camp`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camp_minder: Option<PersonId>,
    /// The unnamed people who follow the player, each lot under a captain
    /// ([`crate::bands`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hired_bands: Vec<crate::bands::Band>,
    /// Who was hired where, in the last week.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hirings: Vec<crate::bands::Hiring>,
    /// True while the camp is only a rough halt: no tents, no fire, and half
    /// the rest ([`crate::Command::RoughHalt`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rough_halt: bool,
    /// The minute at which the evening went on something, until the party
    /// sleeps or moves on ([`World::evening_is_spent`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evening_spent_at: Option<u64>,
    /// The fireside talks already told, by key ([`crate::talks`]).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub talks_told: BTreeSet<String>,
    /// The minute at which each of these last happened to the company.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lately: BTreeMap<crate::talks::Happening, u64>,
    /// The minute at which each of the company who died did
    /// ([`crate::mourning`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lost: BTreeMap<PersonId, u64>,
    /// Talks to draw on in place of the game's ([`World::set_talks`]).
    #[serde(skip)]
    pub(crate) own_talks: Option<std::sync::Arc<crate::talks::TalkPool>>,
    /// The minute ([`World::absolute_minute`]) the camp's last fire goes
    /// out, if one was lit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_until: Option<u64>,
    /// The leaguestones by the roads. A save from before them has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leaguestones: Vec<Leaguestone>,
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
    /// The party's places in a caravan, while it has them
    /// ([`crate::caravan`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ride: Option<crate::caravan::Ride>,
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
    /// The people nobody may kill, by key: Felydian, until the story has him
    /// assassinated. They can still be beaten, wounded and captured. A save
    /// from before this was kept protects him too.
    #[serde(default = "essential_people")]
    pub essential: BTreeSet<String>,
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
    /// The tales people tell of the player ([`crate::mythos`]), in the order
    /// they happened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tales: Vec<Tale>,
    /// How the player stands with the Beyonds ([`crate::favor`]).
    #[serde(default, skip_serializing_if = "Favor::is_empty")]
    pub favor: Favor,
    /// The texts the player holds ([`crate::library`]).
    #[serde(default, skip_serializing_if = "Library::is_empty")]
    pub library: Library,
    /// The grave act the player is thinking about, while the talk waits at
    /// [`crate::favor::DOUBT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_doubt: Option<Doubt>,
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

    /// Whether the party is out of any town or place: on a road, or off it
    /// in open country. `party_at` then still names the last place it was.
    pub fn away(&self) -> bool {
        self.journey.is_some() || self.off_road.is_some()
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
            None if self.off_road.is_some() => i64::from(self.off_road.as_ref()?.cell.map_cell().y),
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
        let mut weather = *self.party_weather_since_epoch(climates)?.last()?;
        if let Some(sky) = self.weather_override {
            weather.sky = sky;
            weather.visibility = sky.visibility();
        }
        Some(weather)
    }

    /// The weather where the party is for every hour from the start of this
    /// weather epoch to now, as drawn: a pinned sky
    /// ([`World::weather_override`]) is not in it. The view's clouds drift on
    /// its winds.
    pub fn party_weather_since_epoch(
        &self,
        climates: &crate::weather::Climates,
    ) -> Option<Vec<crate::weather::Weather>> {
        let region = self.party_region();
        let key = region.map_or(crate::weather::DEFAULT_CLIMATE, |r| r.climate());
        Some(crate::weather::weather_since_epoch(
            self.game_seed(),
            climates.climate(key)?,
            region.map_or("", |r| r.key.key()),
            crate::weather::absolute_hour(self.world_time()),
        ))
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

    /// Writes the whole world as text, for saving.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }

    /// Reads a world written by [`World::to_ron`].
    pub fn from_ron(text: &str) -> Result<World, String> {
        let text = crate::save::respell_people(text);
        let mut world: World = ron::from_str(&text).map_err(|e| e.to_string())?;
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
        for sheet in self.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            drop_repeated_tongues(&mut sheet.tongues);
        }
        self.give_old_party_its_horses();
        self.give_old_party_its_means();
        self.give_old_weapons_their_numbers();
    }

    /// Gives the party of a save from before animals had owners the horses
    /// it had: those that had been in a fight as they were, dead ones too,
    /// and a fresh one to each other member if it was riding.
    fn give_old_party_its_horses(&mut self) {
        let mut had = std::mem::take(&mut self.old_horses);
        if std::mem::replace(&mut self.animals_owned, true) {
            return;
        }
        let horse = crate::mob::MobId::new(crate::mob::HORSE);
        let Some(def) = crate::mob::mob(&horse) else {
            return;
        };
        if self.travel_mode == TravelMode::Horse {
            for id in self.party_members() {
                had.entry(id)
                    .or_insert_with(|| crate::mob::Condition::fresh(def));
            }
        }
        for (owner, condition) in had {
            if owner.index() < self.people.len() {
                self.animals.push(crate::mob::Animal {
                    name: crate::mob::animal_name(&self.animals),
                    mob: horse.clone(),
                    owner,
                    condition,
                });
            }
        }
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

/// Who a save from before [`World::essential`] protects.
fn essential_people() -> BTreeSet<String> {
    BTreeSet::from(["felydian-reilgyn".to_string()])
}
