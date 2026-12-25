//! Commands go in, events come out. The rules of the world live here.

use crate::apokrupha::RITE_HOURS;
use crate::calendar::{Date, HOURS_PER_DAY, MINUTES_PER_HOUR};
use crate::camp_ground::CampLayout;
use crate::character::{
    Character, EffectKind, EffectPayload, EquipSlot, Equipped, Item, ItemType, Role, Tongue,
    BASE_FATIGUE, MAX_ATTITUDE, MIN_ATTITUDE,
};
use crate::combat::{
    ActorKey, CombatEvent, Fate, FightCause, Outcome as FightOutcome, Plan, PlanError, ReasonTag,
    RiteUnmoved, Severity,
};
use crate::crime::{CrimeId, CrimeRecord, CrimeReport, CrimeStatus};
use crate::crossing::CrossingState;
use crate::deeds::Deed;
use crate::dialogue::Action;
use crate::faction::{Faction, FactionId, FactionKind, RoleId, MAX_HOSTILITY, MIN_HOSTILITY};
use crate::fatigue::{
    self, recovered, Activity, CAMP_RECOVERY_PER_MINUTE, INN_RECOVERY_PER_MINUTE,
};
use crate::favor::Beyond;
use crate::ids::{PersonId, PlaceId, SiteId};
use crate::knowledge::{Knowledge, MapCell, RevealSource, MAX_AREA_SIDE};
use crate::library::{SCHOLAR_HOURS, TEXT_HOURS};
use crate::mob::{MobId, Offend, Patron};
use crate::npc::Standing;
use crate::quest::{Outcome, BACK};
use crate::schedule::Schedule;
use crate::skills::{Skill, SkillLock};
use crate::sky::SKY_TURNS_AT_HOUR;
use crate::town::{walk_minutes, CellPos, TownWalk, SUBCELLS_PER_CELL, WALK_CELLS_PER_MINUTE};
use crate::units::{Distance, GameMinutes, Terrain, TravelMode};
use crate::world::{
    BeforeJoining, Homeward, JournalEntry, Journey, Place, PlaceKind, Road, SiteKind, TimeMode,
    World,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

pub use creation::PlayerSetup;
pub use debug::{DebugCommand, Stat};
use error::missing_node;
pub use error::{CommandError, NOT_BY_YOU};
pub use event::{Event, MemberFatigue, MemberResilience};
pub use items::Packed;

mod camp;
mod caravan;
mod clock;
mod creation;
mod debug;
mod dialogue;
mod error;
mod event;
mod factions;
mod items;
mod journal;
mod party;
mod schedule;
mod study;
mod town;
mod trade;
mod travel;
mod violence;

pub(crate) use violence::LOST_COMPANION;

/// Pitching camp takes an hour. It does not sleep and does not spend supplies.
pub const MAKE_CAMP_HOURS: u32 = 1;
/// Sleeping in camp takes eight hours. That is the night.
pub const REST_HOURS: u32 = 8;
/// How long a night's fire still glows after the party wakes, for a night
/// watch that burned the last wood. PLACEHOLDER.
pub const EMBER_HOURS: u32 = 1;
/// Packing the camp up takes an hour.
pub const PACK_UP_HOURS: u32 = 1;
/// A night at an inn or a residence takes eight hours, the same length as
/// sleeping in camp. The date rolls only when those hours cross midnight.
pub const INN_HOURS: u32 = REST_HOURS;
/// The shortest wait the player can order.
pub const MIN_WAIT_HOURS: u32 = 1;
/// The longest wait the player can order. Zero and anything above this are
/// refused, and the world is left unchanged.
pub const MAX_WAIT_HOURS: u32 = 24;
/// One explicit step of the clock, in turn-based time.
pub const STEP_HOURS: u32 = 1;
/// One game minute per real minute. This matches the host clock.
pub const MIN_TIME_SCALE: u32 = 1;
/// The fastest real-time clock: one game minute per real second. Zero and
/// anything above this are refused, and the world is left unchanged.
pub const MAX_TIME_SCALE: u32 = 60;
/// Real milliseconds in one game minute, before the time scale.
const REAL_MS_PER_GAME_MINUTE: u128 = 60_000;
/// Real milliseconds in one game second, before the time scale.
const REAL_MS_PER_GAME_SECOND: u128 = 1_000;
/// Seconds in a game minute.
pub const SECONDS_PER_MINUTE: u32 = 60;

/// Why the clock was asked to move. Every change of date, hour, or minute
/// goes through [`World::advance`] with one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdvanceKind {
    /// Minutes the host measured on its own clock, already multiplied by
    /// [`World::time_scale`]. Applied only in [`TimeMode::RealTime`], and
    /// only while the world clock is not paused. [`World::advance`] does
    /// not scale these minutes again.
    Elapsed,
    /// A command spends this time: camp, rest, pack, sleep, or an explicit
    /// step. Applied in either mode.
    Spend,
    /// Travel or wait. A road encounter can stop this before the order ends.
    Pass,
}

/// How far [`World::advance`] actually moved the clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockAdvance {
    /// Minutes added to the clock. Less than the request when a pause hook
    /// stopped the advance early.
    pub minutes: u32,
    pub events: Vec<Event>,
    /// True when a pause hook stopped the advance before the request was done.
    pub stopped: bool,
}

/// ASSUMPTION: the encounter chance on a road the player adds by hand.
pub const NEW_ROAD_ENCOUNTER_CHANCE: u32 = 15;

/// Whole game minutes in `real_ms` at `scale`, and the real milliseconds
/// still short of the next one.
///
/// `scale` is game minutes per real minute. One matches the host clock.
/// Zero is read as one, so a save that lost its scale still runs. Camp,
/// sleep, travel, and the other commands do not use this. Only a host
/// turning its own elapsed time into an [`AdvanceKind::Elapsed`] call does.
pub fn game_minutes(real_ms: u128, scale: u32) -> (u32, u128) {
    let scale = u128::from(scale.max(MIN_TIME_SCALE));
    let game_ms = real_ms.saturating_mul(scale);
    let minutes_u128 = game_ms / REAL_MS_PER_GAME_MINUTE;
    if minutes_u128 > u128::from(u32::MAX) {
        return (u32::MAX, 0);
    }
    let minutes = minutes_u128 as u32;
    let used_real = u128::from(minutes) * REAL_MS_PER_GAME_MINUTE / scale;
    (minutes, real_ms.saturating_sub(used_real))
}

/// Whole game seconds in `real_ms` at `scale`, and the real milliseconds
/// still short of the next one. The real-time clock moves by these, through
/// [`World::advance_seconds`]. Zero `scale` is read as one.
pub fn game_seconds(real_ms: u128, scale: u32) -> (u32, u128) {
    let scale = u128::from(scale.max(MIN_TIME_SCALE));
    let seconds_u128 = real_ms.saturating_mul(scale) / REAL_MS_PER_GAME_SECOND;
    if seconds_u128 > u128::from(u32::MAX) {
        return (u32::MAX, 0);
    }
    let seconds = seconds_u128 as u32;
    let used_real = u128::from(seconds) * REAL_MS_PER_GAME_SECOND / scale;
    (seconds, real_ms.saturating_sub(used_real))
}

/// Real milliseconds until the next game minute shows, at `scale`, with
/// the clock `second` seconds into the minute and `carry_real_ms` toward
/// the next second.
pub fn real_ms_until_next_minute_from(second: u32, carry_real_ms: u128, scale: u32) -> u128 {
    let scale = u128::from(scale.max(MIN_TIME_SCALE));
    let (_, rest) = game_seconds(carry_real_ms, scale as u32);
    let into_minute = u128::from(second.min(SECONDS_PER_MINUTE)) * REAL_MS_PER_GAME_SECOND
        + rest.saturating_mul(scale);
    REAL_MS_PER_GAME_MINUTE
        .saturating_sub(into_minute)
        .div_ceil(scale)
        .max(1)
}

/// Real milliseconds until the next game minute, at `scale`.
///
/// A host uses this to wake in time for the next minute on screen. At 1×
/// a fresh carry waits one real minute. At 60× it waits one real second.
pub fn real_ms_until_next_game_minute(carry_real_ms: u128, scale: u32) -> u128 {
    let (_, rest) = game_minutes(carry_real_ms, scale);
    let scale = u128::from(scale.max(MIN_TIME_SCALE));
    let into = rest.saturating_mul(scale);
    let left_game = REAL_MS_PER_GAME_MINUTE.saturating_sub(into);
    left_game.div_ceil(scale).max(1)
}

/// After fatigue has fallen below this, road camping stops here until a night
/// at an inn or a residence.
const ROAD_REST_CEILING: u32 = 50;
/// Fatigue a missing ration costs each party member who has a sheet.
pub const MISSING_FOOD_FATIGUE: u32 = 5;
/// Health a dry camp costs each party member who has a sheet.
pub const MISSING_WATER_HEALTH: u32 = 5;
/// Resilience a camp without a fire costs each party member who has a sheet.
pub const MISSING_WOOD_RESILIENCE: u32 = 5;
/// Resilience a night in camp with a fire restores. PLACEHOLDER (rites and
/// wards, P1).
pub const CAMP_FIRE_RESILIENCE: u32 = 5;
/// Resilience a night in a bed, at an inn or a residence, restores.
/// PLACEHOLDER (rites and wards, P1).
pub const BED_RESILIENCE: u32 = 15;
/// What a night at an inn costs, in copper. Any coins pay it. A residence costs nothing.
pub const INN_COPPER: u32 = 5;

/// Something the player asks the world to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// Character creation: the player's name and the sheet they chose. The
    /// first thing that can happen in a game; refused once the journey has
    /// started ([`World::journey_started`]). The pack and the stats stay as
    /// the data gives them.
    ConfigurePlayer(PlayerSetup),
    /// Travel along the road to `to` for `time`, in the party's
    /// [`World::travel_mode`], covering what that mode covers in it
    /// ([`crate::TravelMode::distance_in`]), then stop. The order ends early
    /// at the destination. `to` is a neighbour, or the place the current
    /// journey is already bound for. Fatigue accrues by the minute
    /// ([`crate::fatigue`]). Refused when the order would drop any member who
    /// has a sheet below zero; the world is left unchanged.
    Travel { to: PlaceId, time: GameMinutes },
    /// Walk the road toward `to` until the party has walked `walked` of it,
    /// counted from the place it set out from: the road walked a cell at a
    /// time in the generated world (C2 step 35, [`crate::Bubble::step`]).
    /// The time is the road time for the distance covered, so walking a road
    /// in many short orders spends the same minutes and fatigue, and rolls
    /// the same daily encounters, as fast-travelling it with
    /// [`Command::Travel`]. Starting from a place sets out on the road, as
    /// [`Command::Travel`] does. On the road, `to` is the place the journey
    /// is bound for, or the place it set out from, which turns the party
    /// around: the journey then runs back, with `walked` counted from the
    /// far end. Reaching the road's length arrives. On foot only
    /// (Casimir, 7 Dec 2026: the slice is on foot).
    WalkRoad { to: PlaceId, walked: Distance },
    /// Step off the road, or on across open country, to the world cell
    /// `cell` (C2 step 36): the party's macro position becomes that world
    /// point. `quarters` is what the step costs in quarter-seconds of game
    /// time ([`crate::offroad`]), and `terrain` the ground it crosses, for
    /// fatigue. Whole minutes pass as the quarters add up, with the daily
    /// encounter roll off the road ([`crate::OFF_ROAD_ENCOUNTER_CHANCE`]).
    /// The journey it stepped off is kept as [`crate::OffRoad::left`]. On
    /// foot only.
    StepOffRoad {
        cell: crate::space::WorldCell,
        quarters: u32,
        terrain: Terrain,
    },
    /// Take the road from `from` to `to`, `walked` along it, with the party
    /// walking toward `to`: from open country, or from another road where the
    /// two meet. Takes no time: the way to it was paid with
    /// [`Command::StepOffRoad`] or by walking the other road.
    JoinRoad {
        from: PlaceId,
        to: PlaceId,
        walked: Distance,
    },
    /// Step to the next-door cell `cell` (column, row) of the town grid: the
    /// town walked a cell at a time in the generated world
    /// ([`crate::Bubble::step`]). `quarters` is what the step costs in
    /// quarter-seconds of game time ([`crate::offroad`]).
    StepInTown { cell: (u32, u32), quarters: u32 },
    /// Travel from now on in `mode`: on foot, on horseback, which takes a
    /// horse for each member, or by caravan, which takes a wagon at hand and
    /// two oxen ([`World::missing_for`]).
    SetTravelMode { mode: TravelMode },
    /// Give up the party's places in the caravan it rides with, in a town
    /// or on the road ([`crate::caravan`]).
    LeaveCaravan,
    /// Walk to a site inside the place where the party is. In a place with a
    /// town grid this walks to the site's cell, as [`Command::MoveTo`] does.
    /// In a place without one the party is there at once.
    Walk { to: SiteId },
    /// Walk across the town grid to `cell` (column, row), along the shortest
    /// path [`crate::TownGrid::path`] finds. Turn-based, the walk spends its
    /// minutes and the party arrives before this returns. In real time the
    /// party sets off, and [`World::advance`] moves it as the clock runs.
    MoveTo { cell: (u32, u32) },
    /// Pitch camp where the party stands, or beside the road when travelling.
    /// Takes [`MAKE_CAMP_HOURS`]. Refused inside a town. Does not sleep, spend
    /// supplies, or restore fatigue. This is a camp where the ground cannot
    /// be read; where it can, the view plans one and sends
    /// [`Command::PitchCamp`].
    MakeCamp,
    /// [`Command::MakeCamp`] with everything standing where `layout` says
    /// ([`crate::plan_camp`]). Refused when it has no place for somebody.
    PitchCamp { layout: CampLayout },
    /// Lie down where the party stands, when there is no room for a camp. It
    /// takes no time to make or to leave. It has no fire, so no watch, no
    /// evening and no resilience, and a night in it gives half the rest.
    RoughHalt,
    /// Sleep in the pitched camp for [`REST_HOURS`]. Spends one food, one
    /// water and one wood when the party carries them. That spend consumes
    /// the item, so its consumed effects fire. A missing supply is a
    /// penalty, not a refusal. The camp stays pitched.
    Rest,
    /// Sleep eight hours where the party stands, when that is an inn or a
    /// residence. An inn costs [`INN_COPPER`]. A residence does not,
    /// unless the site is marked as an inn. The date rolls only when those
    /// hours cross midnight.
    Sleep,
    /// The player studies a tongue, once a day: an evening in the pitched
    /// camp with a companion fluent in it, or a day at a nedia that teaches
    /// it ([`World::lessons`]).
    Study { tongue: Tongue },
    /// The player does penance to the Beyond whose krypt they stand in, when
    /// it has forsaken them: [`crate::favor::PENANCE_HOURS`] hours for each
    /// grave act ([`crate::favor`]).
    DoPenance,
    /// The player adheres to the Apokruphal teaching of a Beyond, once they
    /// have found it ([`crate::apokrupha`]). Takes no time.
    Adhere { beyond: Beyond },
    /// The player renounces the teaching they adhere to, at its Beyond's own
    /// krypt. Takes as long as one penance.
    Renounce,
    /// The player performs the next profane rite of a Beyond that they can
    /// here and now ([`World::profane_rite_here`]), for
    /// [`crate::RITE_HOURS`] hours. Someone near may see it.
    PerformProfaneRite { beyond: Beyond },
    /// The player, a Scholar of its tongue, studies a text they hold, for
    /// [`crate::TEXT_HOURS`] hours. Its scholarly pass opens, with the
    /// Insight in it ([`crate::library`]).
    StudyText { text: String },
    /// The player becomes a Scholar of a tongue, once they have what it asks
    /// for ([`World::scholar_steps`]). It is the day's lesson and takes
    /// [`crate::SCHOLAR_HOURS`] hours.
    BecomeScholar { tongue: Tongue },
    /// The player spends a point on the next rank of a skill
    /// ([`crate::skills`]).
    RaiseSkill { skill: Skill },
    /// Take down the pitched camp. Takes [`PACK_UP_HOURS`]. The party cannot
    /// travel until it does.
    PackUp,
    /// Add an entry to the journal.
    WriteJournal { text: String },
    /// Put a new place on the map, joined by a new road to where the party
    /// stands. It takes the region of the place the party is at.
    AddPlace { name: String, length: Distance },
    /// Take someone into the party as a follower. They must be recruitable
    /// and where the party stands. Turning an offer down needs no command.
    Recruit { person: PersonId },
    /// Set one faction's hostility toward another. 100 is least hostile and 0
    /// is most hostile. A faction's index toward itself stays at 100. Any
    /// other index must lie from [`MIN_HOSTILITY`] to [`MAX_HOSTILITY`].
    SetHostility {
        from: FactionId,
        toward: FactionId,
        index: u32,
    },
    /// Name a faction's head, or clear it with `None`. The head must be a
    /// member of the faction.
    SetFactionHead {
        faction: FactionId,
        person: Option<PersonId>,
    },
    /// Give a member of the faction one of its roles. Assigning the head
    /// role names the head, replacing any. Any other unique role must be
    /// free first.
    AssignRole {
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    },
    /// Take a role from the person who holds it.
    RemoveRole {
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    },
    /// Bring a faction into play, or take it out ([`Faction::active`]).
    SetFactionActive { faction: FactionId, active: bool },
    /// Record a crime with every faction that records it
    /// ([`crate::crime`]).
    RecordCrime(CrimeReport),
    /// Mark one record pardoned or paid. A resolved record stops causing
    /// hostility at once.
    ResolveCrime { id: CrimeId, status: CrimeStatus },
    /// Set an NPC's attitude toward the player, from [`MIN_ATTITUDE`] to
    /// [`MAX_ATTITUDE`]. The player has no attitude.
    SetAttitude { person: PersonId, index: u32 },
    /// Wear an item from the party's packs in `slot`. The item leaves the
    /// pack. The slot refuses an item that does not fit it, and a slot that
    /// already holds something. `who` is the one of the party who wears it,
    /// the player when `None`.
    Equip {
        item: String,
        slot: EquipSlot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<PersonId>,
    },
    /// Take the item in `slot` off and return it to its wearer's pack.
    /// `who` is as for [`Command::Equip`].
    Unequip {
        slot: EquipSlot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<PersonId>,
    },
    /// Fire the use effects of an item in the player's pack. The item stays
    /// in the pack. Consumed effects do not fire. When any reveal among
    /// them would be refused, none of them fires.
    Use { item: String },
    /// Leave `count` of an item behind for good, out of the packs of the
    /// whole party, the player's first. Accepted on the road. Worn items
    /// and story items are not dropped.
    Drop { item: String, count: u32 },
    /// Tell the player of a crossing, or mark an area of the map explored,
    /// for anything the host raises: exploring, a quest, a test. Accepted on
    /// the road. Raises an event only when something is new
    /// ([`crate::knowledge`]).
    Reveal { knowledge: Knowledge },
    /// Set a crossing's state: intact, damaged, destroyed or closed. The
    /// change is logged with its minute, and NPC trips replan from it
    /// ([`crate::trip`]). Accepted on the road.
    SetCrossingState {
        crossing: String,
        state: CrossingState,
    },
    /// Interact with a nearby NPC. In a city that is someone at the site the
    /// party stands at, or a follower. One friendly enough opens a
    /// conversation; one too hostile to talk to opens a fight instead.
    Interact { person: PersonId },
    /// Close a deal with a merchant the party is near ([`crate::trade`]):
    /// buy and sell these goods, by key and count, and settle the
    /// difference in coins. What the whole party carries can be sold. Takes
    /// [`crate::DEAL_MINUTES`]. Refused as a whole when any part of it
    /// cannot be done.
    Trade {
        person: PersonId,
        #[serde(default)]
        buy: BTreeMap<String, u32>,
        #[serde(default)]
        sell: BTreeMap<String, u32>,
    },
    /// Say one of the lines on offer, by its place in
    /// [`World::dialogue_options`].
    Say { line: usize },
    /// Leave the conversation.
    EndConversation,
    /// Replace an NPC's schedule. The next whereabouts lookup follows the new cycle.
    SetSchedule {
        person: PersonId,
        schedule: Schedule,
    },
    /// Jump the clock forward by `hours`, from [`MIN_WAIT_HOURS`] to
    /// [`MAX_WAIT_HOURS`]. Zero and anything above the maximum are refused
    /// and leave the world unchanged. On the road, a road encounter stops
    /// the wait at that point and the rest of the order is not spent.
    Wait { hours: u32 },
    /// Pass [`STEP_HOURS`] on the clock. In turn-based mode this is how time
    /// moves when no other command spends it.
    Step,
    /// Switch the clock between real time and turn-based.
    SetTimeMode { mode: TimeMode },
    /// How many game minutes pass in one real minute, from
    /// [`MIN_TIME_SCALE`] to [`MAX_TIME_SCALE`]. One matches the host clock.
    /// This does not change camp, sleep, travel, wait, or step. Zero and
    /// anything above the maximum are refused and leave the world unchanged.
    SetTimeScale { scale: u32 },
    /// The player joins a faction that is joinable and active, as a further
    /// faction beside their own, with the role when one is given.
    JoinFaction {
        faction: FactionId,
        role: Option<RoleId>,
    },
    /// The player leaves a faction they joined, giving up its roles.
    LeaveFaction { faction: FactionId },
    /// STUB: the player forms a new faction and heads it. Only the faction,
    /// the player's membership and headship are made; hostility, roles,
    /// members and costs are for Act 2's design.
    FormFaction {
        key: String,
        name: String,
        kind: FactionKind,
        parent: Option<FactionId>,
    },
    /// COMBAT: a placeholder until combat exists. The person dies, leaves
    /// the party and can no longer be talked to. When `by` is the player, a
    /// murder is recorded (if the world has that crime kind).
    Kill {
        person: PersonId,
        by: Option<PersonId>,
    },
    /// COMBAT: a placeholder until combat exists. When `by` is the player,
    /// an assault is recorded (if the world has that crime kind).
    Attack {
        person: PersonId,
        by: Option<PersonId>,
    },
    /// The player attacks a person nearby, which opens a fight
    /// ([`crate::combat`]). The player's side opened it, so harming the
    /// person is a crime unless they are a bandit.
    BeginFight { person: PersonId },
    /// Play one round of the fight: the party's plans, by fighter. The other
    /// sides are planned by the world, never from these plans. Party
    /// fighters with no plan hold. The only command a fight accepts.
    SubmitPlans { plans: BTreeMap<ActorKey, Plan> },
    /// Play the fight out: every side, the party's too, follows the world's
    /// orders round after round until it ends, or for at most
    /// [`crate::combat::MAX_AUTO_ROUNDS`] rounds. The same rounds as played
    /// by hand, so the result never depends on how it was played. A fight
    /// the party wins still waits for [`Command::ChooseFate`].
    AutoResolve,
    /// Once the party has won a fight: what happens to one fallen foe
    /// ([`Event::FatesDue`] lists them). The fight ends with the last.
    ChooseFate { fighter: ActorKey, fate: Fate },
    /// Before the first blow of a fight with someone whose kin the player
    /// murdered: pay what the law would ask for it. That ends the fight and
    /// closes the crime ([`crate::vengeance`]).
    PayBloodPrice,
    /// Go after an animal of this species where the party is (C5): a fight
    /// in which the animals mean to get away. The party has stalked to
    /// within Near of them and they have not noticed it yet, so they hold
    /// for the first round. COMBAT: until Fauna's habitats exist, any
    /// huntable species can be hunted anywhere.
    ///
    /// `count` is held to the species' group range; drawn when left out.
    Hunt {
        mob: MobId,
        #[serde(default)]
        count: Option<u8>,
    },
    /// Animals of this species come upon the party where it is, as a
    /// hostile road encounter does: a fight they opened, played by their
    /// temperament. For quests and story events, and tests. `count` is
    /// held to the species' group range.
    MeetMobs { mob: MobId, count: u8 },
    /// A proper rite ends the haunt of spirit `spirit` ([`Event::HauntEnded`],
    /// combat spec 9.1, C8). It always works: this is the dev menu's. The
    /// player's own ways are [`Command::SpeakRite`], a Kraiark's
    /// [`Action::LiftHaunt`] and banishing the spirit in a fight.
    LiftHaunt { spirit: u32 },
    /// In camp, someone in the party sits up by the fire each night, or
    /// nobody does. Roaming wraiths stay away from a watched camp, and the
    /// watcher recovers no fatigue. It lasts until the camp is packed up.
    /// `None` ends the watch.
    SetWatch { watcher: Option<PersonId> },
    /// In camp, `person` takes up `job`, or lays down the one they have. Each
    /// has one at a time, and whoever has it too many gives it up
    /// ([`crate::evening`]).
    SetJob {
        person: PersonId,
        job: Option<crate::evening::Job>,
    },
    /// The evening goes on what `person`, a companion, has to say to the
    /// player ([`crate::talks`]). A conversation opens.
    SitWith { person: PersonId },
    /// The evening goes on a talk between companions at the fire, or a story.
    /// A conversation opens.
    ListenAtFire,
    /// The evening goes on something a quest under way offers for it
    /// ([`crate::quest::NightDeed`]).
    DoAtNight { quest: String, deed: String },
    /// Those of the company in `people`, up to [`crate::company::GO_WITH`],
    /// go with the player from now on, and the rest stay with the company.
    /// Only where the whole company is together
    /// ([`World::company_together`]).
    GoWith { people: Vec<PersonId> },
    /// In camp, `speaker` from the party speaks the rite over the spirit
    /// that haunts the player, at the odds [`World::camp_rite`] gives. One
    /// try a night for each spirit. A correct rite ends the haunt; a wrong
    /// one wakes the spirit, which attacks at once.
    SpeakRite { speaker: PersonId, spirit: u32 },
    /// While the party is held captive ([`crate::captivity`]): the day's one
    /// choice, or waiting until the next dawn. The way out never needs it.
    Captive(crate::captivity::CaptiveChoice),
    /// While the guards at a gate have stopped the party ([`crate::law`]):
    /// the player's answer.
    AnswerGuards(crate::law::LawChoice),
    /// While robbers have stopped the party on the road
    /// ([`crate::robbers`]): the player's answer.
    AnswerRobbers(crate::robbers::RobberChoice),
    /// Let one of the party's captives go, take them in, or kill them
    /// ([`crate::captives`]).
    Captives {
        person: PersonId,
        deal: crate::captives::CaptiveDeal,
    },
    /// Lay someone dead to rest, carry them, search them or give them to
    /// their own people ([`crate::burial`]).
    TendDead {
        person: PersonId,
        tend: crate::burial::Tend,
    },
    /// Answer the companion who asks to leave, or to come back
    /// ([`crate::staying`]).
    AnswerCompanion(crate::staying::Answer),
    /// Leave the camp standing and go on without it, with those who go
    /// ([`crate::standing_camp`]).
    LeaveCamp { split: crate::standing_camp::Split },
    /// Walk back to the standing camp, or to the company waiting here.
    JoinCamp,
    /// Send word to the camp to pack up and come to this place.
    SendForCamp,
    /// Say who minds the camp while the player is away.
    PutInCharge { person: PersonId },
    /// Hire these many of those looking for work at the inn the party is in,
    /// under a companion ([`crate::bands`]).
    Hire {
        captain: PersonId,
        hands: u32,
        fighters: u32,
    },
    /// Send away everyone hired under this companion.
    LetBandGo { captain: PersonId },
    /// Those hired under one companion answer to another.
    HandBandOver { from: PersonId, to: PersonId },
    /// Start a quest at its first stage.
    StartQuest { quest: String },
    /// Move a quest to a stage at once, starting it if need be. For the
    /// editor's test bench and for debugging.
    SetQuestStage { quest: String, stage: String },
    /// Give up a quest whose kind allows it.
    AbandonQuest { quest: String },
    /// DEBUG: the dev menu bends a rule ([`DebugCommand`]). Taken
    /// anywhere, in a fight or a conversation too, and logged like any
    /// other command so the run still replays.
    Debug(DebugCommand),
}

impl World {
    /// The single entry point for changing the world.
    ///
    /// Every command is checked in full before anything changes, so an `Err`
    /// always leaves the world exactly as it was. After a command is
    /// accepted, quests move on ([`World::run_quests`]) and their events
    /// follow the command's. The deeds in all of that ([`crate::deeds`])
    /// come last.
    ///
    /// Once the Pylgrym is dead every command but [`Command::Debug`] is
    /// refused ([`crate::ending`]).
    pub fn apply(&mut self, command: Command) -> Result<Vec<Event>, CommandError> {
        let today = self.date;
        let before = (!self.marks.is_empty()).then(|| self.party_spot());
        let outer = !self.in_command;
        self.in_command = true;
        let result = self.apply_command(command);
        if outer {
            self.in_command = false;
        }
        let mut events = result?;
        self.captor_relents(&mut events);
        self.settle_stop(&mut events);
        self.settle_holdup();
        self.settle_captives(&mut events);
        self.settle_dead(before, &mut events);
        self.settle_bands(&mut events);
        self.start_journey(today);
        // The quests stop with the Pylgrym.
        if outer && !self.pylgrym_dead() {
            let more = self.run_quests(&events);
            events.extend(more);
            let deeds = self.record_deeds(&events);
            events.extend(deeds);
            let minded = self.mind_acts(&events);
            events.extend(minded);
            self.note_happenings(&events);
        }
        Ok(events)
    }

    /// Marks the journey as started, on `today` if it had not before.
    pub(super) fn start_journey(&mut self, today: Date) {
        if !self.journey_started {
            self.journey_started = true;
            self.started_on = Some(today);
        }
    }

    fn apply_command(&mut self, command: Command) -> Result<Vec<Event>, CommandError> {
        let command = match command {
            Command::Debug(debug) => return self.apply_debug(debug),
            // Before the checks below, as any of them means it has started.
            Command::ConfigurePlayer(setup) => return self.configure_player(setup),
            other => other,
        };
        if self.pylgrym_dead() {
            return Err(CommandError::PylgrymDead);
        }
        if self.fight.is_some()
            && !matches!(
                command,
                Command::SubmitPlans { .. }
                    | Command::AutoResolve
                    | Command::ChooseFate { .. }
                    | Command::PayBloodPrice
            )
        {
            return Err(CommandError::InFight);
        }
        // A deal is struck while talking to the merchant, and a party can put
        // something down to make room for what it buys.
        if let Some(speaker) = self.conversation {
            let allowed = match &command {
                Command::Say { .. } | Command::EndConversation | Command::Drop { .. } => true,
                Command::Trade { person, .. } => *person == speaker,
                _ => false,
            };
            if !allowed {
                return Err(CommandError::InConversation);
            }
        }
        if self.is_barred() && !open_while_barred(&command) {
            return Err(CommandError::Stopped);
        }
        // Being held stands in for the checks of the road below: the party
        // can be held on one.
        if self.is_held() {
            if !open_to_a_captive(&command) {
                return Err(CommandError::Held);
            }
        } else if self.off_road.is_some()
            && matches!(command, Command::Travel { .. } | Command::WalkRoad { .. })
        {
            return Err(CommandError::OffTheRoad);
        }
        if !self.is_held()
            && (self.journey.is_some() || self.off_road.is_some())
            && !matches!(
                command,
                Command::Travel { .. }
                    | Command::WalkRoad { .. }
                    | Command::StepOffRoad { .. }
                    | Command::JoinRoad { .. }
                    | Command::MakeCamp
                    | Command::PitchCamp { .. }
                    | Command::RoughHalt
                    | Command::Rest
                    | Command::Study { .. }
                    | Command::StudyText { .. }
                    | Command::BecomeScholar { .. }
                    | Command::RaiseSkill { .. }
                    | Command::Adhere { .. }
                    | Command::PackUp
                    | Command::Wait { .. }
                    | Command::Step
                    | Command::SetTimeMode { .. }
                    | Command::SetTimeScale { .. }
                    | Command::SetTravelMode { .. }
                    | Command::LeaveCaravan
                    | Command::SetHostility { .. }
                    | Command::SetFactionHead { .. }
                    | Command::AssignRole { .. }
                    | Command::RemoveRole { .. }
                    | Command::SetFactionActive { .. }
                    | Command::RecordCrime(..)
                    | Command::ResolveCrime { .. }
                    | Command::SetAttitude { .. }
                    | Command::Equip { .. }
                    | Command::Unequip { .. }
                    | Command::Use { .. }
                    | Command::Drop { .. }
                    | Command::Reveal { .. }
                    | Command::SetCrossingState { .. }
                    | Command::SetSchedule { .. }
                    | Command::JoinFaction { .. }
                    | Command::LeaveFaction { .. }
                    | Command::FormFaction { .. }
                    | Command::Kill { .. }
                    | Command::Attack { .. }
                    | Command::StartQuest { .. }
                    | Command::SetQuestStage { .. }
                    | Command::AbandonQuest { .. }
                    // A fight met on the road is fought there (C5), and
                    // the party can hunt along the way.
                    | Command::SubmitPlans { .. }
                    | Command::AutoResolve
                    | Command::ChooseFate { .. }
                    | Command::Hunt { .. }
                    | Command::MeetMobs { .. }
                    | Command::LiftHaunt { .. }
                    | Command::SpeakRite { .. }
                    | Command::SetWatch { .. }
                    | Command::SetJob { .. }
                    | Command::SitWith { .. }
                    | Command::ListenAtFire
                    | Command::DoAtNight { .. }
                    | Command::Say { .. }
                    | Command::EndConversation
                    | Command::GoWith { .. }
                    | Command::LetBandGo { .. }
                    | Command::HandBandOver { .. }
                    | Command::Captive(..)
                    | Command::AnswerGuards(..)
                    | Command::AnswerRobbers(..)
                    | Command::AnswerCompanion(..)
                    | Command::Captives { .. }
                    | Command::TendDead { .. }
                    | Command::LeaveCamp { .. }
                    | Command::JoinCamp
                    | Command::SendForCamp
                    | Command::PutInCharge { .. }
            )
        {
            return Err(CommandError::OnTheRoad);
        }
        match command {
            Command::Travel { to, time } => self.travel(to, time),
            Command::WalkRoad { to, walked } => self.walk_road(to, walked),
            Command::StepOffRoad {
                cell,
                quarters,
                terrain,
            } => self.step_off_road(cell, quarters, terrain),
            Command::JoinRoad { from, to, walked } => self.join_road(from, to, walked),
            Command::StepInTown { cell, quarters } => self.step_in_town(cell, quarters),
            Command::SetTravelMode { mode } => {
                if self.ride.is_some() {
                    return Err(CommandError::InCaravan);
                }
                if let Some(missing) = self.missing_for(mode) {
                    return Err(CommandError::CannotTravel(missing));
                }
                Ok(self.change_travel_mode(mode))
            }
            Command::LeaveCaravan => self.leave_caravan(),
            Command::Walk { to } => self.walk(to),
            Command::MoveTo { cell } => self.move_to(cell),
            Command::MakeCamp => self.make_camp(),
            Command::PitchCamp { layout } => self.pitch_camp(layout),
            Command::RoughHalt => self.halt_rough(),
            Command::Rest => self.rest(),
            Command::Sleep => self.sleep(),
            Command::Study { tongue } => self.study(tongue),
            Command::StudyText { text } => {
                let events = self.study_text(&text)?;
                Ok(self.pass_hours(events, TEXT_HOURS))
            }
            Command::BecomeScholar { tongue } => {
                let events = self.become_scholar(tongue)?;
                Ok(self.pass_hours(events, SCHOLAR_HOURS))
            }
            Command::DoPenance => self.do_penance(),
            Command::Adhere { beyond } => self.adhere(beyond),
            Command::Renounce => {
                let (events, hours) = self.renounce()?;
                Ok(self.pass_hours(events, hours))
            }
            Command::PerformProfaneRite { beyond } => {
                let events = self.perform_profane_rite(beyond)?;
                Ok(self.pass_hours(events, RITE_HOURS))
            }
            Command::RaiseSkill { skill } => {
                let raised = self.raise_player_skill(skill);
                raised
                    .map(|event| vec![event])
                    .map_err(CommandError::SkillLocked)
            }
            Command::PackUp => self.pack_up(),
            Command::WriteJournal { text } => self.write_journal(text),
            Command::AddPlace { name, length } => self.add_place(name, length),
            Command::Recruit { person } => self.recruit(person),
            Command::SetHostility {
                from,
                toward,
                index,
            } => self.set_hostility(from, toward, index),
            Command::SetFactionHead { faction, person } => self.set_faction_head(faction, person),
            Command::AssignRole {
                faction,
                role,
                person,
            } => self.assign_role(faction, role, person),
            Command::RemoveRole {
                faction,
                role,
                person,
            } => self.remove_role(faction, role, person),
            Command::SetFactionActive { faction, active } => {
                self.set_faction_active(faction, active)
            }
            Command::RecordCrime(report) => self.record_crime(report),
            Command::ResolveCrime { id, status } => self.resolve_crime(id, status),
            Command::SetAttitude { person, index } => self.set_attitude(person, index),
            Command::Equip { item, slot, who } => self.equip(item, slot, who),
            Command::Unequip { slot, who } => self.unequip(slot, who),
            Command::Drop { item, count } => self.drop_item(item, count),
            Command::Use { item } => self.use_item(item),
            Command::Reveal { knowledge } => self.learn(&knowledge, RevealSource::Direct),
            Command::SetCrossingState { crossing, state } => {
                self.set_crossing_state(crossing, state)
            }
            Command::Interact { person } => self.interact(person),
            Command::Trade { person, buy, sell } => self.trade(person, buy, sell),
            Command::Say { line } => self.say(line),
            Command::EndConversation => self.end_conversation(),
            Command::SetSchedule { person, schedule } => self.set_schedule(person, schedule),
            Command::Wait { hours } => self.wait(hours),
            Command::Step => self.step(),
            Command::SetTimeMode { mode } => self.set_time_mode(mode),
            Command::SetTimeScale { scale } => self.set_time_scale(scale),
            Command::JoinFaction { faction, role } => self.join_faction(faction, role),
            Command::LeaveFaction { faction } => self.leave_faction(faction),
            Command::FormFaction {
                key,
                name,
                kind,
                parent,
            } => self.form_faction(key, name, kind, parent),
            Command::Kill { person, by } => self.kill(person, by),
            Command::Attack { person, by } => self.attack(person, by),
            Command::BeginFight { person } => self.player_attacks(person),
            Command::SubmitPlans { plans } => self.submit_plans(plans),
            Command::AutoResolve => self.auto_resolve(),
            Command::ChooseFate { fighter, fate } => self.choose_fate(fighter, fate),
            Command::PayBloodPrice => self.pay_blood_price(),
            Command::Hunt { mob, count } => self.hunt(&mob, count),
            Command::MeetMobs { mob, count } => self.meet_mobs(&mob, count),
            Command::LiftHaunt { spirit } => self.lift_haunt(spirit),
            Command::SetWatch { watcher } => self.set_watch(watcher),
            Command::SetJob { person, job } => self.set_job(person, job),
            Command::SitWith { person } => self.spend_on_talk(Some(person)),
            Command::ListenAtFire => self.spend_on_talk(None),
            Command::DoAtNight { quest, deed } => self.do_at_night(&quest, &deed),
            Command::GoWith { people } => self.choose_who_goes(&people),
            Command::SpeakRite { speaker, spirit } => self.speak_rite(speaker, spirit),
            Command::Captive(choice) => self.captive(choice),
            Command::AnswerGuards(choice) => self.answer_guards(choice),
            Command::AnswerRobbers(choice) => self.answer_robbers(choice),
            Command::AnswerCompanion(answer) => self.answer_companion(answer),
            Command::Captives { person, deal } => self.deal_with_captive(person, deal),
            Command::TendDead { person, tend } => self.tend_dead(person, tend),
            Command::LeaveCamp { split } => self.leave_camp(split),
            Command::JoinCamp => self.join_camp(),
            Command::SendForCamp => self.send_for_camp(),
            Command::PutInCharge { person } => self.put_in_charge(person),
            Command::Hire {
                captain,
                hands,
                fighters,
            } => self.hire(captain, hands, fighters),
            Command::LetBandGo { captain } => self.let_band_go(captain),
            Command::HandBandOver { from, to } => self.hand_band_over(from, to),
            Command::StartQuest { quest } => self.start_quest(&quest),
            Command::SetQuestStage { quest, stage } => self.set_quest_stage(&quest, &stage),
            Command::AbandonQuest { quest } => self.abandon_quest(&quest),
            // Taken off before the checks above, in `apply_command`.
            Command::ConfigurePlayer(_) => unreachable!("setting up the player returns early"),
            Command::Debug(_) => unreachable!("debug commands return early"),
        }
    }
}

/// Whether the party can do this while guards or robbers wait for an
/// answer: answer them, or what a captive could but talk and wait.
fn open_while_barred(command: &Command) -> bool {
    match command {
        Command::AnswerGuards(..) | Command::AnswerRobbers(..) | Command::AnswerCompanion(..) => {
            true
        }
        Command::Captive(..) => false,
        other => open_to_a_captive(other),
    }
}

/// Whether the party can do this while it is held captive: choose what to do
/// with the day, talk, read and write, and use what it still has. The
/// commands that speak for the story or the world, and not for the party,
/// are taken as ever.
fn open_to_a_captive(command: &Command) -> bool {
    matches!(
        command,
        Command::Captive(..)
            | Command::Say { .. }
            | Command::EndConversation
            | Command::Use { .. }
            | Command::WriteJournal { .. }
            | Command::SetTimeMode { .. }
            | Command::SetTimeScale { .. }
            | Command::Reveal { .. }
            | Command::SetHostility { .. }
            | Command::SetFactionHead { .. }
            | Command::AssignRole { .. }
            | Command::RemoveRole { .. }
            | Command::SetFactionActive { .. }
            | Command::RecordCrime(..)
            | Command::ResolveCrime { .. }
            | Command::SetAttitude { .. }
            | Command::SetSchedule { .. }
            | Command::SetCrossingState { .. }
            | Command::Kill { .. }
            | Command::StartQuest { .. }
            | Command::SetQuestStage { .. }
            | Command::AbandonQuest { .. }
            | Command::LiftHaunt { .. }
    )
}

/// How many times the clock reaches noon going from minute `from` to minute
/// `to` of the same day, counting `to` itself but not `from`. `to` may run
/// past the end of the day.
fn noons_crossed(from: u64, to: u64) -> u64 {
    let day = u64::from(HOURS_PER_DAY) * u64::from(MINUTES_PER_HOUR);
    let noon = u64::from(SKY_TURNS_AT_HOUR) * u64::from(MINUTES_PER_HOUR);
    // Count noons up to a minute, shifted so the count never goes negative.
    let up_to = |m: u64| (m + day - noon) / day;
    up_to(to) - up_to(from)
}

fn hours_as_minutes(hours: u32) -> u32 {
    hours.saturating_mul(MINUTES_PER_HOUR)
}

/// Turns a place name into a key: "Old Mill Ford" becomes "old-mill-ford".
fn key_for(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}
