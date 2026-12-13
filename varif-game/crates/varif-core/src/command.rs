//! Commands go in, events come out. The rules of the world live here.

use crate::calendar::{Date, HOURS_PER_DAY, MINUTES_PER_HOUR};
use crate::character::{
    Character, EffectKind, EffectPayload, EquipSlot, Equipped, Item, ItemType, Role, BASE_FATIGUE,
    MAX_ATTITUDE, MIN_ATTITUDE,
};
use crate::combat::{
    ActorKey, CombatEvent, Fate, FightCause, Outcome as FightOutcome, Plan, PlanError, ReasonTag,
    Severity,
};
use crate::crime::{CrimeId, CrimeRecord, CrimeReport, CrimeStatus};
use crate::crossing::CrossingState;
use crate::dialogue::Action;
use crate::faction::{Faction, FactionId, FactionKind, RoleId, MAX_HOSTILITY, MIN_HOSTILITY};
use crate::fatigue::{
    self, recovered, Activity, CAMP_RECOVERY_PER_MINUTE, INN_RECOVERY_PER_MINUTE,
};
use crate::ids::{PersonId, PlaceId, SiteId};
use crate::knowledge::{Knowledge, MapCell, RevealSource, MAX_AREA_SIDE};
use crate::mob::{MobId, Offend, Patron};
use crate::npc::Standing;
use crate::quest::{Outcome, BACK};
use crate::schedule::Schedule;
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

/// Pitching camp takes an hour. It does not sleep and does not spend supplies.
pub const MAKE_CAMP_HOURS: u32 = 1;
/// Sleeping in camp takes eight hours. That is the night.
pub const REST_HOURS: u32 = 8;
/// Packing the camp up takes an hour.
pub const PACK_UP_HOURS: u32 = 1;
/// A night at an inn or a residence takes eight hours, the same length as
/// sleeping in camp. The date rolls only when those hours cross midnight.
const INN_HOURS: u32 = REST_HOURS;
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
/// Copper a night at an inn costs. A residence costs nothing.
pub const INN_COPPER: u32 = 5;

/// Something the player asks the world to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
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
    /// From a road, the journey waits to be taken up again with
    /// [`Command::ReturnToRoad`]. On foot only.
    StepOffRoad {
        cell: crate::space::WorldCell,
        quarters: u32,
        terrain: Terrain,
    },
    /// Back onto the road the party stepped off, `walked` along it from
    /// where its journey set out (C2 step 36). Takes no time: the step onto
    /// the road cell was paid with [`Command::StepOffRoad`].
    ReturnToRoad { walked: Distance },
    /// Travel from now on in `mode`: on foot, on horseback or by caravan.
    /// ASSUMPTION: every mode is open to the party; mounts and wagons are
    /// not items yet.
    SetTravelMode { mode: TravelMode },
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
    /// supplies, or restore fatigue.
    MakeCamp,
    /// Sleep in the pitched camp for [`REST_HOURS`]. Spends one food, one
    /// water and one wood when the party carries them. That spend consumes
    /// the item, so its consumed effects fire. A missing supply is a
    /// penalty, not a refusal. The camp stays pitched.
    Rest,
    /// Sleep eight hours where the party stands, when that is an inn or a
    /// residence. An inn costs [`INN_COPPER`] copper. A residence does not,
    /// unless the site is marked as an inn. The date rolls only when those
    /// hours cross midnight.
    Sleep,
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
    /// Wear an item from the player's pack in `slot`. The item leaves the
    /// pack. The slot refuses an item that does not fit it, and a slot that
    /// already holds something.
    Equip { item: String, slot: EquipSlot },
    /// Take the item in `slot` off and return it to the player's pack.
    Unequip { slot: EquipSlot },
    /// Fire the use effects of an item in the player's pack. The item stays
    /// in the pack. Consumed effects do not fire. When any reveal among
    /// them would be refused, none of them fires.
    Use { item: String },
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
    /// Go after an animal of this species where the party is (C5): a fight
    /// in which the animals mean to get away. The party has stalked to
    /// within Near of them and they have not noticed it yet, so they hold
    /// for the first round. COMBAT: until Fauna's habitats exist, any
    /// huntable species can be hunted anywhere.
    Hunt { mob: MobId },
    /// Animals of this species come upon the party where it is, as a
    /// hostile road encounter does: a fight they opened, played by their
    /// temperament. For quests and story events, and tests. `count` is
    /// held to the species' group range.
    MeetMobs { mob: MobId, count: u8 },
    /// A proper rite ends the haunt of spirit `spirit` ([`Event::HauntEnded`],
    /// combat spec 9.1, C8). PLACEHOLDER: the hook for the rites mechanic,
    /// which is separate and undesigned and will decide which rite is proper
    /// and whether it is performed correctly. Here it always works. In a
    /// fight, banishing a haunting spirit ends its haunt too.
    LiftHaunt { spirit: u32 },
    /// Start a quest at its first stage.
    StartQuest { quest: String },
    /// Move a quest to a stage at once, starting it if need be. For the
    /// editor's test bench and for debugging.
    SetQuestStage { quest: String, stage: String },
    /// Give up a quest whose kind allows it.
    AbandonQuest { quest: String },
}

/// Something that happened in the world as the result of a command.
///
/// **Dates on events that take time.** An event's `on` is the date the
/// player reads it under, so it follows what the event reports:
///
/// - Movement and waiting ([`Event::Traveled`], [`Event::Waited`],
///   [`Event::Stepped`]) report where the party *arrived*, so they are
///   dated at the end, after the clock moved and after any
///   [`Event::DayPassed`] they caused.
/// - Camp and sleep ([`Event::Slept`], [`Event::Camped`], [`Event::Rested`],
///   [`Event::PackedUp`]) report the action as it *began* (a night settled
///   into, a camp pitched or struck), so they are dated at the start,
///   before the clock moved, and come ahead of any [`Event::DayPassed`]
///   the action brings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Departed {
        from: PlaceId,
        to: PlaceId,
        on: Date,
    },
    DayPassed {
        date: Date,
    },
    RoadEncounter {
        from: PlaceId,
        to: PlaceId,
        on: Date,
    },
    /// The party walked `distance` in `time` in this order and stopped.
    /// `left` is what remains of the road. Zero means the next event is the
    /// arrival. `on`, `hour` and `minute` are when it stopped.
    Traveled {
        from: PlaceId,
        to: PlaceId,
        distance: Distance,
        left: Distance,
        time: GameMinutes,
        on: Date,
        hour: u32,
        minute: u32,
        /// Fatigue of each party member who has a sheet, after this order.
        fatigue: Vec<MemberFatigue>,
    },
    /// The party pitched camp beside the road. The night has not passed.
    CampedOnRoad {
        from: PlaceId,
        to: PlaceId,
        on: Date,
    },
    Arrived {
        at: PlaceId,
        on: Date,
    },
    /// The party came into a place with sites by one of its gates.
    EnteredBy {
        at: PlaceId,
        gate: SiteId,
        on: Date,
    },
    /// The party walked from one site to another inside a place. `from` is
    /// `None` if it was not standing at any site.
    Walked {
        at: PlaceId,
        from: Option<SiteId>,
        to: SiteId,
        on: Date,
    },
    /// In real time, the party set off across the town grid toward `to`, a
    /// walk of `cells` steps that will take `minutes` game minutes.
    WalkStarted {
        at: PlaceId,
        to: (u32, u32),
        cells: u32,
        minutes: u32,
    },
    /// The party finished a walk on a cell where no site stands.
    ReachedCell {
        at: PlaceId,
        cell: (u32, u32),
        on: Date,
    },
    /// The party pitched camp. The night has not passed and nothing was spent.
    Camped {
        at: PlaceId,
        on: Date,
    },
    /// The party slept in its pitched camp and the night passed.
    Rested {
        at: PlaceId,
        on: Date,
        /// Fatigue of each party member who has a sheet, after the night.
        fatigue: Vec<MemberFatigue>,
        /// True when the party spent one of that supply. False means it was
        /// missing, and the penalty for it was applied.
        spent_food: bool,
        spent_water: bool,
        spent_wood: bool,
    },
    /// The pitched camp was taken down.
    PackedUp {
        at: PlaceId,
        on: Date,
    },
    /// The party slept eight hours at an inn or a residence.
    Slept {
        at: PlaceId,
        site: SiteId,
        on: Date,
        /// Fatigue of each party member who has a sheet, after the night.
        fatigue: Vec<MemberFatigue>,
        /// Copper paid. Zero at a residence. An inn pays [`INN_COPPER`].
        copper: u32,
    },
    JournalWritten {
        at: PlaceId,
        on: Date,
    },
    PlaceAdded {
        place: PlaceId,
        from: PlaceId,
        length: Distance,
        on: Date,
    },
    /// Someone where the party has just arrived could join it. The front end
    /// asks the player, and answers yes with [`Command::Recruit`].
    RecruitOffered {
        person: PersonId,
        at: PlaceId,
        on: Date,
    },
    /// Someone joined the party as a follower.
    Recruited {
        person: PersonId,
        at: PlaceId,
        on: Date,
    },
    /// The party travels in `mode` from now on.
    TravelModeChanged {
        mode: TravelMode,
    },
    /// The player learned of a crossing.
    CrossingRevealed {
        crossing: String,
        source: RevealSource,
    },
    /// The player explored the map cells between `from` and `to`, lowest
    /// first. `cells` counts the ones that were new.
    AreaRevealed {
        from: MapCell,
        to: MapCell,
        cells: u64,
        source: RevealSource,
    },
    /// A crossing's state changed.
    CrossingStateChanged {
        crossing: String,
        state: CrossingState,
    },
    /// A follower was sent away at `at`, and sets off for `home`: where
    /// their schedule, or their post, has them. `home` is `at` when they
    /// are home already.
    Dismissed {
        person: PersonId,
        at: PlaceId,
        home: PlaceId,
        on: Date,
    },
    /// One faction's hostility toward another changed.
    HostilityChanged {
        from: FactionId,
        toward: FactionId,
        index: u32,
    },
    /// A faction's head changed. `None` means it has none now.
    FactionHeadChanged {
        faction: FactionId,
        head: Option<PersonId>,
    },
    /// A person took a role other than the head role.
    RoleAssigned {
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    },
    /// A person gave up a role other than the head role.
    RoleRemoved {
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    },
    /// A faction came into play, or left it.
    FactionActiveChanged {
        faction: FactionId,
        active: bool,
    },
    /// A faction recorded a crime. One crime can be recorded by several.
    CrimeRecorded {
        id: CrimeId,
        faction: FactionId,
        offender: PersonId,
        victim: Option<PersonId>,
        kind: String,
        weight: u32,
    },
    /// A record was pardoned or paid.
    CrimeResolved {
        id: CrimeId,
        status: CrimeStatus,
    },
    /// An NPC's attitude toward the player changed.
    AttitudeChanged {
        person: PersonId,
        index: u32,
    },
    /// The player put an item from the pack into a slot.
    Equipped {
        person: PersonId,
        item: String,
        slot: EquipSlot,
    },
    /// The player took an item out of a slot and put it back in the pack.
    Unequipped {
        person: PersonId,
        item: String,
        slot: EquipSlot,
    },
    /// The player used an item in the pack. The item is still carried.
    Used {
        person: PersonId,
        item: String,
    },
    /// A use or consumed effect fired.
    EffectFired {
        person: PersonId,
        item: String,
        kind: EffectKind,
        payload: EffectPayload,
    },
    /// A conversation began. While it lasts, only [`Command::Say`] and
    /// [`Command::EndConversation`] are accepted.
    ConversationOpened {
        person: PersonId,
        standing: Standing,
        /// What the NPC says first: the line of the entry node of their
        /// dialogue tree. Blank for a default tree.
        opening: String,
    },
    /// The player said a line, and the NPC answered with `reply`, which may be
    /// blank.
    Said {
        person: PersonId,
        text: String,
        reply: String,
    },
    ConversationEnded {
        person: PersonId,
    },
    /// A dialogue action set a world flag.
    FlagSet {
        flag: String,
    },
    /// A dialogue action cleared a world flag.
    FlagCleared {
        flag: String,
    },
    /// An NPC handed items from their pack to the player.
    ItemGiven {
        person: PersonId,
        item: String,
        count: u32,
    },
    /// The player handed items from the pack to an NPC.
    ItemTaken {
        person: PersonId,
        item: String,
        count: u32,
    },
    /// Items were made from nothing and given to the player.
    ItemGranted {
        item: String,
        count: u32,
    },
    /// A conversation ended in a fight. [`Event::FightBegan`] follows once
    /// the conversation has closed.
    CombatStarted {
        person: PersonId,
    },
    /// An NPC became willing, or unwilling, to join the party.
    RecruitableChanged {
        person: PersonId,
        recruitable: bool,
    },
    /// The NPC is too hostile to talk to, so interacting with them starts
    /// combat: [`Event::FightBegan`] follows.
    TooHostileToTalk {
        person: PersonId,
        friendliness: u32,
    },
    /// An NPC's schedule was replaced.
    ScheduleChanged {
        person: PersonId,
    },
    /// The party waited `hours` hours. This is how far the clock moved, which
    /// is shorter than the order when a road encounter stopped it.
    Waited {
        hours: u32,
        on: Date,
        hour: u32,
        minute: u32,
    },
    /// An explicit step moved the clock.
    Stepped {
        on: Date,
        hour: u32,
        minute: u32,
    },
    /// The clock changed mode.
    TimeModeChanged {
        mode: TimeMode,
    },
    /// How many game minutes now pass in one real minute.
    TimeScaleChanged {
        scale: u32,
    },
    /// A quest started. `known` is false for an unseen quest; a front end
    /// leaves those out.
    QuestStarted {
        quest: String,
        known: bool,
    },
    /// A quest moved from one stage to another.
    QuestStageChanged {
        quest: String,
        from: String,
        to: String,
        known: bool,
    },
    /// An objective of a quest's stage was done.
    ObjectiveDone {
        quest: String,
        objective: String,
        known: bool,
    },
    /// A quest ended. `reason` names the kind rule that ended it, if one did.
    QuestEnded {
        quest: String,
        outcome: Outcome,
        reason: Option<String>,
        known: bool,
    },
    /// An unseen quest became known.
    QuestRevealed {
        quest: String,
    },
    /// A dialogue choice signalled a quest.
    QuestSignal {
        quest: String,
        name: String,
    },
    /// A topic was attached to a person.
    TopicAdded {
        person: PersonId,
        topic: String,
    },
    /// A topic was detached from a person.
    TopicRemoved {
        person: PersonId,
        topic: String,
    },
    /// Quests kept waking each other, and the check stopped after
    /// [`crate::quest::MAX_QUEST_ROUNDS`] rounds.
    QuestLoopStopped,
    /// The player joined a faction.
    JoinedFaction {
        faction: FactionId,
        role: Option<RoleId>,
    },
    /// The player left a faction.
    LeftFaction {
        faction: FactionId,
    },
    /// The player formed a faction.
    FactionFormed {
        faction: FactionId,
    },
    /// Someone was killed: by the placeholder command, or as a fallen
    /// fighter's fate.
    Killed {
        person: PersonId,
        by: Option<PersonId>,
    },
    /// Someone was attacked: by the placeholder command, or by a fighter's
    /// first strike at them in a fight.
    Attacked {
        person: PersonId,
        by: Option<PersonId>,
    },
    /// A fight opened ([`crate::combat`]). The clock is turn-based until it
    /// ends, and only [`Command::SubmitPlans`] is accepted.
    FightBegan {
        fight: u32,
        cause: FightCause,
    },
    /// One round of the fight was played. `events` are the round's, for the
    /// view to play back sub-step by sub-step. `reasons` says why each
    /// fighter the planner played did what it did, shown only now that the
    /// round is played (AI design R5).
    FightRound {
        round: u32,
        events: Vec<CombatEvent>,
        #[serde(default)]
        reasons: BTreeMap<ActorKey, ReasonTag>,
    },
    /// The fight is over and written back to the sheets.
    FightEnded {
        fight: u32,
        outcome: FightOutcome,
    },
    /// The party won a fight and these fallen foes wait for the player's
    /// [`Command::ChooseFate`]. The fight is not over until each has one.
    FatesDue {
        fighters: Vec<ActorKey>,
    },
    /// A fallen fighter's copper was taken (the Rob fate).
    Robbed {
        person: PersonId,
        by: Option<PersonId>,
        copper: u32,
    },
    /// A fallen fighter was taken captive (the Capture fate). COMBAT:
    /// nothing holds a captive yet; quests and the story can react.
    Captured {
        person: PersonId,
        by: Option<PersonId>,
    },
    /// A fallen fighter was left to get up (the Leave fate).
    Spared {
        person: PersonId,
        by: Option<PersonId>,
    },
    /// A wound closed ([`crate::combat::Wound`]).
    WoundHealed {
        person: PersonId,
        severity: Severity,
    },
    /// What a road encounter met (C5): `count` of a species. A hostile
    /// group opens a fight at once ([`Event::FightBegan`] follows); any
    /// other keeps its distance.
    MobsMet {
        mob: MobId,
        count: u8,
        hostile: bool,
    },
    /// A beaten animal was killed (the Kill fate), leaving a carcass.
    MobKilled {
        mob: MobId,
        fighter: ActorKey,
        by: Option<PersonId>,
        carcass: u32,
    },
    /// A beaten animal was left to limp away (the Leave fate).
    MobSpared {
        mob: MobId,
        fighter: ActorKey,
        by: Option<PersonId>,
    },
    /// An animal under a god's or a faction's protection was harmed (Fauna
    /// 6.10; Decided, 3 Dec 2026: the cost is the patron's own). Nothing
    /// applies the cost yet: favour and standing read this when they exist.
    Offence {
        mob: MobId,
        trigger: Offend,
        by: Option<PersonId>,
        patron: Patron,
        standing: i32,
        place: PlaceId,
    },
    /// A carcass spoiled and is gone.
    CarcassSpoiled {
        carcass: u32,
        mob: MobId,
    },
    /// A spirit the party beat was banished: a rite or a spirit-bane blow
    /// brought it down, so it is ended, not only beaten (C7). No fate is
    /// chosen for it.
    SpiritBanished {
        mob: MobId,
        fighter: ActorKey,
        by: Option<PersonId>,
    },
    /// A kryptid's body was slain with an ordinary weapon (the Kill fate,
    /// C7). It leaves no carcass, and its spirit survives (Decided, 8 Dec
    /// 2026): haunting (C8) starts a haunt from this.
    KryptidBodySlain {
        mob: MobId,
        fighter: ActorKey,
        by: Option<PersonId>,
    },
    /// A spirit began to haunt the player (combat spec 9.1, C8): it takes
    /// [`crate::combat::HAUNT_RESILIENCE_PENALTY`] off the player's maximum
    /// resilience until a proper rite ends it.
    HauntStarted {
        spirit: u32,
        mob: MobId,
        source: crate::combat::HauntSource,
    },
    /// A haunting spirit came back to attack, as `fighter` in the fight in
    /// progress: after nights in the mountains, or because the party met
    /// new wraiths (C8).
    HauntReemerged {
        spirit: u32,
        mob: MobId,
        fighter: ActorKey,
    },
    /// The fight a haunting spirit came back for ended without a rite
    /// ending it: the haunt goes on, quiet again (Decided, 8 Dec 2026).
    HauntDormant {
        spirit: u32,
        mob: MobId,
    },
    /// A proper rite ended a haunt: the spirit is eradicated, and the
    /// player's maximum resilience comes back (C8).
    HauntEnded {
        spirit: u32,
        mob: MobId,
    },
    /// A party member's horse was killed under them in a fight (C7). The
    /// party goes on foot ([`Event::TravelModeChanged`] follows when it
    /// was riding).
    HorseKilled {
        rider: PersonId,
    },
}

impl Event {
    /// True for a quest event the player has not seen: an event of an unseen
    /// quest. Front ends leave these out of what they show.
    pub fn unseen(&self) -> bool {
        match self {
            Event::QuestStarted { known, .. }
            | Event::QuestStageChanged { known, .. }
            | Event::ObjectiveDone { known, .. }
            | Event::QuestEnded { known, .. } => !known,
            Event::QuestSignal { .. } | Event::TopicAdded { .. } | Event::TopicRemoved { .. } => {
                true
            }
            _ => false,
        }
    }
}

/// Why a command was refused. A refused command changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    UnknownPlace(PlaceId),
    AlreadyThere,
    NoRoad {
        from: PlaceId,
        to: PlaceId,
    },
    EmptyJournalEntry,
    EmptyPlaceName,
    PlaceExists(String),
    NoDistance,
    /// The party is between places, and this command does not belong there.
    OnTheRoad,
    /// A travel order named no time.
    NoHours,
    /// The place has nowhere inside it to walk to.
    NowhereToWalk,
    /// The place has no town grid to walk across.
    NoTownGrid,
    /// The cell is off the town grid.
    OffGrid,
    /// The cell cannot be stood on.
    NotWalkable,
    /// No walk across the grid reaches the cell from where the party stands.
    Unreachable,
    UnknownSite(SiteId),
    UnknownPerson(PersonId),
    /// The world has no faction with this key.
    UnknownFaction(FactionId),
    /// The person is not a member of the faction, so cannot head it.
    NotAMember {
        faction: FactionId,
        person: PersonId,
    },
    /// The faction has no role with this key.
    UnknownRole {
        faction: FactionId,
        role: RoleId,
    },
    /// The unique role is held by someone else.
    RoleTaken {
        faction: FactionId,
        role: RoleId,
        holder: PersonId,
    },
    /// The person does not hold that role.
    DoesNotHoldRole {
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    },
    /// The world has no crime kind with this key.
    UnknownCrimeKind(String),
    /// The world has no crime record with this id.
    UnknownCrime(CrimeId),
    /// The record is already pardoned or paid.
    CrimeNotOpen(CrimeId),
    AlreadyInParty,
    /// The person is not following the party, so cannot be dismissed.
    NotFollowing,
    /// A crossing to reveal has a blank key.
    BlankCrossing,
    /// An area to reveal is wider or taller than [`MAX_AREA_SIDE`] cells.
    AreaTooLarge,
    /// No crossing has this key.
    UnknownCrossing(String),
    /// A crossing on the road is closed to the party's travel mode.
    CrossingClosed(String),
    /// The person is somewhere other than where the party stands.
    NotHere,
    /// The person will not join the party.
    NotRecruitable,
    /// A hostility or attitude index was outside 0 to 100.
    IndexOutOfRange,
    /// A faction's hostility toward itself stays at 100, the least hostile.
    HostilityTowardItself,
    /// The person is not an NPC, so they have no attitude.
    NoAttitude,
    /// The travel order would drop a party member's fatigue below zero.
    TooTired,
    /// A schedule span lasts no hours.
    EmptySpan,
    /// A travel span walks between two places that no road joins.
    NoRoadForLeg {
        from: PlaceId,
        to: PlaceId,
    },
    /// A travel span's place is not the end of the road it walks toward.
    LegNotToPlace,
    /// A span names a site and a road at once.
    SiteOnTheRoad,
    /// The party is not standing at an inn or a residence.
    NotAtAnInn,
    /// A camp is already pitched.
    AlreadyCamped,
    /// No camp is pitched.
    NotCamped,
    /// The party must pack up first: before it travels, or sleeps at an inn.
    StillCamped,
    /// The party is inside a town or temple city, and cannot pitch camp there.
    CannotCampInTown,
    /// An inn night costs copper the party does not have.
    CannotAfford,
    /// The party has no player.
    NoPlayer,
    /// The player's pack does not hold this item.
    NotCarrying(String),
    /// The item does not fit the slot.
    DoesNotFit {
        item: String,
        slot: EquipSlot,
    },
    /// The slot already holds an item.
    SlotTaken(EquipSlot),
    /// The slot is empty.
    SlotEmpty(EquipSlot),
    /// Only an NPC can be talked to.
    NotAnNpc,
    /// A conversation is under way and must be ended first.
    InConversation,
    /// A fight is on, and only [`Command::SubmitPlans`],
    /// [`Command::AutoResolve`] and [`Command::ChooseFate`] are accepted.
    InFight,
    /// There is no fight to play a round of.
    NoFight,
    /// A plan was given for a fighter not on the party's side.
    NotYourFighter(ActorKey),
    /// No fate is waiting to be chosen for this fighter.
    NoFateDue(ActorKey),
    /// An animal can only be killed or left (C5).
    FateNotForAnimals(Fate),
    /// Only a spirit gives [`Fate::Haunt`]; the player never chooses it
    /// (C8).
    HauntIsNotAChoice,
    /// No spirit with this id haunts the player (C8).
    UnknownHaunt(u32),
    /// No species has this key.
    UnknownMob(MobId),
    /// This species is not hunted: it is owned or tame.
    NotHuntable(MobId),
    /// The species never meets the party as a foe: a working or tame
    /// animal, or a sprait (C7).
    NeverAFoe(MobId),
    /// The round's plans were refused ([`crate::combat::PlanError`]).
    BadPlan(PlanError),
    /// There is no conversation to say anything in.
    NotInConversation,
    /// No line on offer has this number.
    UnknownLine(usize),
    /// The NPC has a dialogue tree, but none of its entries holds, so they
    /// have nothing to say.
    NothingToSay,
    /// An action of a dialogue choice could not be carried out, so none of
    /// the choice took effect. Holds the reason.
    ActionFailed(String),
    /// A dialogue tree names a node it does not have.
    MissingNode(String),
    /// A wait was not from 1 to 24 hours.
    BadWait,
    /// A time scale was not from 1 to 60.
    BadTimeScale,
    /// The world has no quest with this key.
    UnknownQuest(String),
    /// The quest has started already.
    QuestStarted(String),
    /// The quest has not started, or is over.
    QuestNotStarted(String),
    /// The quest has no stage with this key.
    UnknownStage {
        quest: String,
        stage: String,
    },
    /// The quest's kind does not allow giving it up.
    CannotAbandon(String),
    /// The faction cannot be joined now: not joinable, or not in play.
    NotJoinable(FactionId),
    /// The player belongs to the faction already.
    AlreadyMember(FactionId),
    /// The player does not belong to the faction, or it is their own.
    NotInFaction(FactionId),
    /// A faction with this key exists, or the key is not a good one.
    BadFactionKey(String),
    /// The person is dead.
    Dead(PersonId),
    /// An action about the NPC being talked to ran with no NPC (in a quest).
    NoSpeaker,
    /// No person has this key.
    UnknownPersonKey(String),
    /// The person has no topic with this id.
    UnknownTopic(String),
    /// Walking a road cell by cell is on foot only for now.
    NotOnFoot,
    /// A walk along the road must end further along it than the party is,
    /// and no further than its end.
    NotAlongRoad,
    /// Stepping off the road needs a road to step off, or the party
    /// already off one.
    NotOnARoad,
    /// The party is off the road: it walks back to it first.
    OffTheRoad,
    /// The party is not off the road.
    NotOffRoad,
}

/// One party member's fatigue after a night that changed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberFatigue {
    pub person: PersonId,
    pub fatigue: u32,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::UnknownPlace(id) => write!(f, "there is no place with id {}", id.0),
            CommandError::AlreadyThere => write!(f, "the party is already there"),
            CommandError::NoRoad { .. } => write!(f, "no road leads there from here"),
            CommandError::EmptyJournalEntry => write!(f, "a journal entry needs some words"),
            CommandError::EmptyPlaceName => write!(f, "a new place needs a name"),
            CommandError::PlaceExists(name) => {
                write!(f, "there is already a place called \"{name}\"")
            }
            CommandError::OnTheRoad => write!(f, "the party is on the road"),
            CommandError::NoHours => write!(f, "say how long to travel"),
            CommandError::NowhereToWalk => write!(f, "there is nowhere to walk to here"),
            CommandError::NoTownGrid => write!(f, "this place has no streets to walk"),
            CommandError::OffGrid => write!(f, "that is outside the town"),
            CommandError::NotWalkable => write!(f, "no one can stand there"),
            CommandError::Unreachable => write!(f, "there is no way to walk there from here"),
            CommandError::UnknownSite(id) => write!(f, "there is no site with id {} here", id.0),
            CommandError::UnknownPerson(id) => write!(f, "there is no person with id {}", id.0),
            CommandError::UnknownFaction(id) => write!(f, "there is no faction \"{}\"", id.key()),
            CommandError::UnknownRole { faction, role } => write!(
                f,
                "the faction \"{}\" has no role \"{}\"",
                faction.key(),
                role.key()
            ),
            CommandError::RoleTaken {
                faction,
                role,
                holder,
            } => write!(
                f,
                "the role \"{}\" of \"{}\" is unique and held by person {}",
                role.key(),
                faction.key(),
                holder.0
            ),
            CommandError::DoesNotHoldRole {
                faction,
                role,
                person,
            } => write!(
                f,
                "person {} does not hold the role \"{}\" of \"{}\"",
                person.0,
                role.key(),
                faction.key()
            ),
            CommandError::UnknownCrimeKind(key) => write!(f, "there is no crime kind \"{key}\""),
            CommandError::UnknownCrime(id) => write!(f, "there is no crime record {}", id.0),
            CommandError::CrimeNotOpen(id) => {
                write!(f, "crime record {} is already pardoned or paid", id.0)
            }
            CommandError::NotAMember { faction, person } => write!(
                f,
                "person {} is not a member of the faction \"{}\"",
                person.0,
                faction.key()
            ),
            CommandError::AlreadyInParty => write!(f, "they are already in the party"),
            CommandError::NotFollowing => write!(f, "they are not following the party"),
            CommandError::BlankCrossing => write!(f, "a crossing to reveal needs a key"),
            CommandError::UnknownCrossing(key) => write!(f, "there is no crossing \"{key}\""),
            CommandError::CrossingClosed(key) => {
                write!(f, "the crossing \"{key}\" is closed to the party")
            }
            CommandError::AreaTooLarge => write!(
                f,
                "an area to reveal may be at most {MAX_AREA_SIDE} cells across"
            ),
            CommandError::NotHere => write!(f, "they are not here"),
            CommandError::InFight => {
                write!(
                    f,
                    "a fight is on: only a round of plans or a fate is accepted"
                )
            }
            CommandError::NoFight => write!(f, "there is no fight"),
            CommandError::NotYourFighter(key) => {
                write!(f, "{key:?} is not on the party's side")
            }
            CommandError::NoFateDue(key) => write!(f, "no fate is due for {key:?}"),
            CommandError::FateNotForAnimals(fate) => {
                write!(
                    f,
                    "an animal can be killed or left, not given {}",
                    fate.name()
                )
            }
            CommandError::HauntIsNotAChoice => {
                write!(
                    f,
                    "only a spirit can haunt; choose kill, rob, capture or leave"
                )
            }
            CommandError::UnknownHaunt(spirit) => {
                write!(f, "no spirit {spirit} haunts the player")
            }
            CommandError::UnknownMob(id) => write!(f, "there is no animal \"{id}\""),
            CommandError::NotHuntable(id) => write!(f, "{id} is not hunted"),
            CommandError::NeverAFoe(id) => write!(f, "{id} never meets the party as a foe"),
            CommandError::BadPlan(error) => write!(f, "{error}"),
            CommandError::NotRecruitable => write!(f, "they will not join the party"),
            CommandError::NoDistance => {
                write!(f, "the road to a new place must be longer than 0 leagues")
            }
            CommandError::IndexOutOfRange => {
                write!(
                    f,
                    "the index must lie from {MIN_HOSTILITY} to {MAX_HOSTILITY}"
                )
            }
            CommandError::HostilityTowardItself => {
                write!(
                    f,
                    "a faction's hostility toward itself stays at {MAX_HOSTILITY}"
                )
            }
            CommandError::NoAttitude => write!(f, "they have no attitude toward the player"),
            CommandError::TooTired => write!(f, "the party is too tired to travel that long"),
            CommandError::EmptySpan => write!(f, "a schedule span needs at least one hour"),
            CommandError::NoRoadForLeg { from, to } => {
                write!(
                    f,
                    "no road joins places {} and {} for that travel span",
                    from.0, to.0
                )
            }
            CommandError::LegNotToPlace => {
                write!(f, "a travel span must be in the place its road leads to")
            }
            CommandError::SiteOnTheRoad => {
                write!(f, "a span cannot name both a site and a road")
            }
            CommandError::NotAtAnInn => {
                write!(f, "the party is not at an inn or a residence")
            }
            CommandError::AlreadyCamped => write!(f, "the party is already camped"),
            CommandError::NotCamped => write!(f, "the party is not camped"),
            CommandError::StillCamped => write!(f, "the party must pack up first"),
            CommandError::CannotCampInTown => {
                write!(f, "the party cannot camp inside a town or temple city")
            }
            CommandError::CannotAfford => write!(f, "the party cannot pay for the inn"),
            CommandError::NoPlayer => write!(f, "there is no player"),
            CommandError::NotCarrying(name) => {
                write!(f, "the pack does not hold \"{name}\"")
            }
            CommandError::DoesNotFit { item, slot } => {
                write!(f, "\"{item}\" does not fit the {slot}")
            }
            CommandError::SlotTaken(slot) => write!(f, "the {slot} already holds an item"),
            CommandError::SlotEmpty(slot) => write!(f, "nothing is worn on the {slot}"),
            CommandError::NotAnNpc => write!(f, "only an NPC can be talked to"),
            CommandError::InConversation => {
                write!(
                    f,
                    "the player is talking and must end the conversation first"
                )
            }
            CommandError::NotInConversation => write!(f, "the player is not talking to anyone"),
            CommandError::UnknownLine(n) => write!(f, "there is no line {n} to say"),
            CommandError::NothingToSay => write!(f, "they have nothing to say to you"),
            CommandError::MissingNode(key) => {
                write!(f, "the dialogue has no node called \"{key}\"")
            }
            CommandError::UnknownQuest(key) => write!(f, "there is no quest \"{key}\""),
            CommandError::QuestStarted(key) => write!(f, "the quest \"{key}\" has started already"),
            CommandError::QuestNotStarted(key) => {
                write!(f, "the quest \"{key}\" is not under way")
            }
            CommandError::UnknownStage { quest, stage } => {
                write!(f, "the quest \"{quest}\" has no stage \"{stage}\"")
            }
            CommandError::CannotAbandon(key) => {
                write!(f, "the quest \"{key}\" cannot be abandoned")
            }
            CommandError::NotJoinable(faction) => {
                write!(f, "{} cannot be joined now", faction.key())
            }
            CommandError::AlreadyMember(faction) => {
                write!(f, "the player already belongs to {}", faction.key())
            }
            CommandError::NotInFaction(faction) => {
                write!(f, "the player cannot leave {}", faction.key())
            }
            CommandError::BadFactionKey(key) => {
                write!(f, "\"{key}\" is taken or is not a good faction key")
            }
            CommandError::Dead(id) => write!(f, "person {} is dead", id.0),
            CommandError::NoSpeaker => write!(f, "this action needs someone to talk to"),
            CommandError::UnknownPersonKey(key) => write!(f, "there is no person \"{key}\""),
            CommandError::UnknownTopic(id) => write!(f, "there is no topic \"{id}\""),
            CommandError::ActionFailed(why) => {
                write!(f, "the choice could not be carried out: {why}")
            }
            CommandError::BadWait => write!(f, "wait from 1 to 24 hours"),
            CommandError::BadTimeScale => write!(f, "the time scale must be from 1 to 60"),
            CommandError::NotOnFoot => write!(f, "walking the road is on foot only"),
            CommandError::NotOnARoad => write!(f, "there is no road here to step off"),
            CommandError::OffTheRoad => write!(f, "the party is off the road"),
            CommandError::NotOffRoad => write!(f, "the party is not off the road"),
            CommandError::NotAlongRoad => {
                write!(
                    f,
                    "the walk must end further along the road, and not past its end"
                )
            }
        }
    }
}

impl std::error::Error for CommandError {}

/// The error for a dialogue tree that points at a node it does not have.
fn missing_node(key: &str) -> CommandError {
    CommandError::MissingNode(key.to_string())
}

impl World {
    /// The single entry point for changing the world.
    ///
    /// Every command is checked in full before anything changes, so an `Err`
    /// always leaves the world exactly as it was. After a command is
    /// accepted, quests move on ([`World::run_quests`]) and their events
    /// follow the command's.
    pub fn apply(&mut self, command: Command) -> Result<Vec<Event>, CommandError> {
        let outer = !self.in_command;
        self.in_command = true;
        let result = self.apply_command(command);
        if outer {
            self.in_command = false;
        }
        let mut events = result?;
        if outer {
            let more = self.run_quests(&events);
            events.extend(more);
        }
        Ok(events)
    }

    fn apply_command(&mut self, command: Command) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_some()
            && !matches!(
                command,
                Command::SubmitPlans { .. } | Command::AutoResolve | Command::ChooseFate { .. }
            )
        {
            return Err(CommandError::InFight);
        }
        if self.conversation.is_some()
            && !matches!(command, Command::Say { .. } | Command::EndConversation)
        {
            return Err(CommandError::InConversation);
        }
        if self.off_road.is_some()
            && matches!(
                command,
                Command::Travel { .. }
                    | Command::WalkRoad { .. }
                    | Command::MakeCamp
                    | Command::Rest
                    | Command::PackUp
                    | Command::Wait { .. }
                    | Command::Step
            )
        {
            // ASSUMPTION: camping and waiting off the road come later.
            return Err(CommandError::OffTheRoad);
        }
        if (self.journey.is_some() || self.off_road.is_some())
            && !matches!(
                command,
                Command::Travel { .. }
                    | Command::WalkRoad { .. }
                    | Command::StepOffRoad { .. }
                    | Command::ReturnToRoad { .. }
                    | Command::MakeCamp
                    | Command::Rest
                    | Command::PackUp
                    | Command::Wait { .. }
                    | Command::Step
                    | Command::SetTimeMode { .. }
                    | Command::SetTimeScale { .. }
                    | Command::SetTravelMode { .. }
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
            Command::ReturnToRoad { walked } => self.return_to_road(walked),
            Command::SetTravelMode { mode } => {
                self.travel_mode = mode;
                Ok(vec![Event::TravelModeChanged { mode }])
            }
            Command::Walk { to } => self.walk(to),
            Command::MoveTo { cell } => self.move_to(cell),
            Command::MakeCamp => self.make_camp(),
            Command::Rest => self.rest(),
            Command::Sleep => self.sleep(),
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
            Command::Equip { item, slot } => self.equip(item, slot),
            Command::Unequip { slot } => self.unequip(slot),
            Command::Use { item } => self.use_item(item),
            Command::Reveal { knowledge } => self.learn(&knowledge, RevealSource::Direct),
            Command::SetCrossingState { crossing, state } => {
                self.set_crossing_state(crossing, state)
            }
            Command::Interact { person } => self.interact(person),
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
            Command::Hunt { mob } => self.hunt(&mob),
            Command::MeetMobs { mob, count } => self.meet_mobs(&mob, count),
            Command::LiftHaunt { spirit } => self.lift_haunt(spirit),
            Command::StartQuest { quest } => self.start_quest(&quest),
            Command::SetQuestStage { quest, stage } => self.set_quest_stage(&quest, &stage),
            Command::AbandonQuest { quest } => self.abandon_quest(&quest),
        }
    }

    /// See [`Command::JoinFaction`].
    fn join_faction(
        &mut self,
        faction: FactionId,
        role: Option<RoleId>,
    ) -> Result<Vec<Event>, CommandError> {
        let def = self
            .faction(&faction)
            .ok_or_else(|| CommandError::UnknownFaction(faction.clone()))?;
        if !def.joinable || !def.active {
            return Err(CommandError::NotJoinable(faction));
        }
        let player = self.player_index()?;
        if self.sheet_mut(player)?.belongs_to(&faction) {
            return Err(CommandError::AlreadyMember(faction));
        }
        let mut trial = self.clone();
        trial.sheet_mut(player)?.secondary.push(faction.clone());
        let mut events = vec![Event::JoinedFaction {
            faction: faction.clone(),
            role: role.clone(),
        }];
        if let Some(role) = role {
            events.extend(trial.assign_role(faction, role, PersonId(player as u32))?);
        }
        *self = trial;
        Ok(events)
    }

    /// See [`Command::LeaveFaction`].
    fn leave_faction(&mut self, faction: FactionId) -> Result<Vec<Event>, CommandError> {
        let player = self.player_index()?;
        let id = PersonId(player as u32);
        let sheet = self.sheet_mut(player)?;
        if !sheet.secondary.contains(&faction) {
            return Err(CommandError::NotInFaction(faction));
        }
        sheet.secondary.retain(|f| f != &faction);
        let mut events = Vec::new();
        if self.heads.get(&faction) == Some(&id) {
            self.heads.remove(&faction);
            events.push(Event::FactionHeadChanged {
                faction: faction.clone(),
                head: None,
            });
        }
        if let Some(roles) = self.role_holders.get_mut(&faction) {
            for (role, holders) in roles.iter_mut() {
                if holders.contains(&id) {
                    holders.retain(|h| *h != id);
                    events.push(Event::RoleRemoved {
                        faction: faction.clone(),
                        role: role.clone(),
                        person: id,
                    });
                }
            }
        }
        events.insert(0, Event::LeftFaction { faction });
        Ok(events)
    }

    /// See [`Command::FormFaction`]. A stub: see the command.
    fn form_faction(
        &mut self,
        key: String,
        name: String,
        kind: FactionKind,
        parent: Option<FactionId>,
    ) -> Result<Vec<Event>, CommandError> {
        let good = !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        let id = FactionId::new(key.clone());
        if !good || self.faction(&id).is_some() {
            return Err(CommandError::BadFactionKey(key));
        }
        if let Some(parent) = &parent {
            if self.faction(parent).is_none() {
                return Err(CommandError::UnknownFaction(parent.clone()));
            }
        }
        let player = self.player_index()?;
        let mut faction = Faction::new(id.clone(), name, false);
        faction.kind = kind;
        faction.parent = parent;
        self.factions.push(faction);
        self.sheet_mut(player)?.secondary.push(id.clone());
        self.heads.insert(id.clone(), PersonId(player as u32));
        Ok(vec![
            Event::FactionFormed {
                faction: id.clone(),
            },
            Event::FactionHeadChanged {
                faction: id,
                head: Some(PersonId(player as u32)),
            },
        ])
    }

    /// The living NPC with this id.
    fn living_npc(&self, id: PersonId) -> Result<&crate::world::Person, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        if person.dead {
            return Err(CommandError::Dead(id));
        }
        Ok(person)
    }

    /// Records a crime of `kind` by `by` against `victim`, when `by` is the
    /// player and the world knows the kind. Placeholder combat only.
    pub(crate) fn combat_crime(
        &mut self,
        kind: &str,
        victim: PersonId,
        by: Option<PersonId>,
    ) -> Vec<Event> {
        let player = self.player_id();
        if by.is_none() || by != player || !self.crime_kinds.iter().any(|k| k.key == kind) {
            return Vec::new();
        }
        self.record_crime(CrimeReport {
            kind: kind.to_string(),
            offender: by.expect("checked"),
            victim: Some(victim),
            place: Some(self.party_at),
        })
        .unwrap_or_default()
    }

    /// See [`Command::Kill`].
    fn kill(&mut self, id: PersonId, by: Option<PersonId>) -> Result<Vec<Event>, CommandError> {
        self.living_npc(id)?;
        if let Some(by) = by {
            self.person(by).ok_or(CommandError::UnknownPerson(by))?;
        }
        let person = &mut self.people[id.index()];
        person.dead = true;
        person.in_party = false;
        person.recruitable = false;
        let mut events = vec![Event::Killed { person: id, by }];
        events.extend(self.combat_crime("murder", id, by));
        Ok(events)
    }

    /// See [`Command::BeginFight`].
    fn player_attacks(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        self.living_npc(id)?;
        if self.people[id.index()].in_party {
            return Err(CommandError::AlreadyInParty);
        }
        if !self.nearby_npcs().contains(&id) {
            return Err(CommandError::NotHere);
        }
        self.begin_fight(FightCause::PlayerAttack { person: id }, &[id])
    }

    /// See [`Command::Attack`].
    fn attack(&mut self, id: PersonId, by: Option<PersonId>) -> Result<Vec<Event>, CommandError> {
        self.living_npc(id)?;
        if let Some(by) = by {
            self.person(by).ok_or(CommandError::UnknownPerson(by))?;
        }
        let mut events = vec![Event::Attacked { person: id, by }];
        events.extend(self.combat_crime("assault", id, by));
        Ok(events)
    }

    fn set_hostility(
        &mut self,
        from: FactionId,
        toward: FactionId,
        index: u32,
    ) -> Result<Vec<Event>, CommandError> {
        if from == toward {
            return Err(CommandError::HostilityTowardItself);
        }
        if !(MIN_HOSTILITY..=MAX_HOSTILITY).contains(&index) {
            return Err(CommandError::IndexOutOfRange);
        }
        for faction in [&from, &toward] {
            if self.faction(faction).is_none() {
                return Err(CommandError::UnknownFaction(faction.clone()));
            }
        }
        self.hostility.set(&from, &toward, index);
        Ok(vec![Event::HostilityChanged {
            from,
            toward,
            index,
        }])
    }

    fn set_faction_head(
        &mut self,
        faction: FactionId,
        person: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        if self.faction(&faction).is_none() {
            return Err(CommandError::UnknownFaction(faction));
        }
        match person {
            Some(id) => {
                let who = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
                let member = who.sheet.as_ref().is_some_and(|s| s.belongs_to(&faction));
                if !member {
                    return Err(CommandError::NotAMember {
                        faction,
                        person: id,
                    });
                }
                self.heads.insert(faction.clone(), id);
            }
            None => {
                self.heads.remove(&faction);
            }
        }
        Ok(vec![Event::FactionHeadChanged {
            faction,
            head: person,
        }])
    }

    fn assign_role(
        &mut self,
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    ) -> Result<Vec<Event>, CommandError> {
        let def = self
            .faction(&faction)
            .ok_or_else(|| CommandError::UnknownFaction(faction.clone()))?;
        let head_role = def.head_role();
        let role_def = def.role(&role).ok_or_else(|| CommandError::UnknownRole {
            faction: faction.clone(),
            role: role.clone(),
        })?;
        if role == head_role {
            return self.set_faction_head(faction, Some(person));
        }
        let who = self
            .person(person)
            .ok_or(CommandError::UnknownPerson(person))?;
        if !who.sheet.as_ref().is_some_and(|s| s.belongs_to(&faction)) {
            return Err(CommandError::NotAMember { faction, person });
        }
        let held = self.holders(&faction, &role);
        if held.contains(&person) {
            return Ok(Vec::new());
        }
        if role_def.unique {
            if let Some(&holder) = held.first() {
                return Err(CommandError::RoleTaken {
                    faction,
                    role,
                    holder,
                });
            }
        }
        self.role_holders
            .entry(faction.clone())
            .or_default()
            .entry(role.clone())
            .or_default()
            .push(person);
        Ok(vec![Event::RoleAssigned {
            faction,
            role,
            person,
        }])
    }

    fn remove_role(
        &mut self,
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    ) -> Result<Vec<Event>, CommandError> {
        let def = self
            .faction(&faction)
            .ok_or_else(|| CommandError::UnknownFaction(faction.clone()))?;
        if def.role(&role).is_none() {
            return Err(CommandError::UnknownRole { faction, role });
        }
        if role == def.head_role() {
            if self.head_of(&faction) != Some(person) {
                return Err(CommandError::DoesNotHoldRole {
                    faction,
                    role,
                    person,
                });
            }
            return self.set_faction_head(faction, None);
        }
        let removed = match self.role_holders.get_mut(&faction) {
            Some(roles) => {
                let removed = roles.get_mut(&role).is_some_and(|people| {
                    let before = people.len();
                    people.retain(|p| *p != person);
                    people.len() != before
                });
                roles.retain(|_, people| !people.is_empty());
                removed
            }
            None => false,
        };
        self.role_holders.retain(|_, roles| !roles.is_empty());
        if !removed {
            return Err(CommandError::DoesNotHoldRole {
                faction,
                role,
                person,
            });
        }
        Ok(vec![Event::RoleRemoved {
            faction,
            role,
            person,
        }])
    }

    fn set_faction_active(
        &mut self,
        faction: FactionId,
        active: bool,
    ) -> Result<Vec<Event>, CommandError> {
        let entry = self
            .factions
            .iter_mut()
            .find(|f| f.id == faction)
            .ok_or_else(|| CommandError::UnknownFaction(faction.clone()))?;
        if entry.active == active {
            return Ok(Vec::new());
        }
        entry.active = active;
        Ok(vec![Event::FactionActiveChanged { faction, active }])
    }

    fn record_crime(&mut self, report: CrimeReport) -> Result<Vec<Event>, CommandError> {
        let kind = self
            .crime_kinds
            .iter()
            .find(|k| k.key == report.kind)
            .cloned()
            .ok_or_else(|| CommandError::UnknownCrimeKind(report.kind.clone()))?;
        let offender = self
            .person(report.offender)
            .ok_or(CommandError::UnknownPerson(report.offender))?;
        let place = match report.place {
            Some(place) => {
                self.place(place).ok_or(CommandError::UnknownPlace(place))?;
                Some(place)
            }
            None => Some(offender.at),
        };
        if let Some(victim) = report.victim {
            self.person(victim)
                .ok_or(CommandError::UnknownPerson(victim))?;
        }
        let charged_to = self.charged_to(report.offender);
        let at = self.absolute_hour();
        let mut events = Vec::new();
        for (faction, victim_role, role_weight) in self.recording_factions(report.victim, place) {
            let id = CrimeId(self.crimes.len() as u32);
            let weight = (u64::from(kind.severity) * u64::from(role_weight) / 100) as u32;
            self.crimes.push(CrimeRecord {
                id,
                kind: kind.key.clone(),
                offender: report.offender,
                victim: report.victim,
                faction: faction.clone(),
                victim_role,
                charged_to: charged_to.clone(),
                place,
                at,
                weight,
                status: CrimeStatus::Open,
            });
            events.push(Event::CrimeRecorded {
                id,
                faction,
                offender: report.offender,
                victim: report.victim,
                kind: kind.key.clone(),
                weight,
            });
        }
        Ok(events)
    }

    fn resolve_crime(
        &mut self,
        id: CrimeId,
        status: CrimeStatus,
    ) -> Result<Vec<Event>, CommandError> {
        let record = self
            .crimes
            .get_mut(id.0 as usize)
            .ok_or(CommandError::UnknownCrime(id))?;
        if record.status != CrimeStatus::Open {
            return Err(CommandError::CrimeNotOpen(id));
        }
        if status == CrimeStatus::Open {
            return Ok(Vec::new());
        }
        record.status = status;
        Ok(vec![Event::CrimeResolved { id, status }])
    }

    fn set_attitude(&mut self, id: PersonId, index: u32) -> Result<Vec<Event>, CommandError> {
        if !(MIN_ATTITUDE..=MAX_ATTITUDE).contains(&index) {
            return Err(CommandError::IndexOutOfRange);
        }
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        let Some(follower) = person.sheet.as_ref().and_then(|sheet| match sheet.role {
            Role::Npc { follower, .. } => Some(follower),
            Role::Player => None,
        }) else {
            return Err(CommandError::NoAttitude);
        };
        let sheet = self.people[id.index()]
            .sheet
            .as_mut()
            .expect("checked above");
        sheet.role = Role::Npc {
            follower,
            attitude: index,
        };
        Ok(vec![Event::AttitudeChanged { person: id, index }])
    }

    fn interact(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        let standing = self.standing(id).ok_or(CommandError::NotAnNpc)?;
        if !self.nearby_npcs().contains(&id) {
            return Err(CommandError::NotHere);
        }
        if !standing.will_talk() {
            let mut events = vec![Event::TooHostileToTalk {
                person: id,
                friendliness: standing.friendliness,
            }];
            events.extend(self.begin_fight(FightCause::TooHostileToTalk { person: id }, &[id])?);
            return Ok(events);
        }
        let (key, topic) = self.opening_of(id).ok_or(CommandError::NothingToSay)?;
        let node = self.node_of(id, &key).ok_or_else(|| missing_node(&key))?;
        // An opening topic's actions run as the conversation opens.
        let mut more = Vec::new();
        if let Some((topic_id, topic)) = topic {
            more = self.apply_actions(Some(id), &topic.choice.actions)?;
            if topic.once {
                more.extend(self.detach_topic(id, &topic_id));
            }
        }
        self.conversation = Some(id);
        self.conversation_node = Some(key);
        self.conversation_hub = None;
        let mut events = vec![Event::ConversationOpened {
            person: id,
            standing,
            opening: node.line,
        }];
        events.extend(more);
        Ok(events)
    }

    /// Runs the `line`-th offered choice: its actions, then on to the next
    /// node, back to the hub, or the end of the conversation.
    fn say(&mut self, line: usize) -> Result<Vec<Event>, CommandError> {
        let person = self.conversation.ok_or(CommandError::NotInConversation)?;
        let offered = self
            .offered(person)
            .get(line)
            .cloned()
            .ok_or(CommandError::UnknownLine(line))?;
        let choice = offered.choice;
        let current = self.current_node_key().to_string();
        let hub = if self.is_hub(person, &current) {
            Some(current)
        } else {
            self.conversation_hub.clone()
        };
        let next_key = match &choice.next {
            Some(key) if key == BACK => hub.clone(),
            other => other.clone(),
        };
        let next = match &next_key {
            Some(key) => Some(self.node_of(person, key).ok_or_else(|| missing_node(key))?),
            None => None,
        };
        let action_events = self.apply_actions(Some(person), &choice.actions)?;
        let fight = action_events
            .iter()
            .any(|event| matches!(event, Event::CombatStarted { .. }));
        let next = if fight { None } else { next };
        let mut events = vec![Event::Said {
            person,
            text: choice.text,
            reply: next
                .as_ref()
                .map(|node| node.line.clone())
                .unwrap_or_default(),
        }];
        events.extend(action_events);
        if let Some(topic_id) = &offered.topic {
            if self.topic_of(person, topic_id).is_some_and(|t| t.once) {
                events.extend(self.detach_topic(person, topic_id));
            }
        }
        match (next, next_key) {
            (Some(_), Some(key)) => {
                self.conversation_node = Some(key);
                self.conversation_hub = hub;
            }
            _ => {
                self.conversation = None;
                self.conversation_node = None;
                self.conversation_hub = None;
                events.push(Event::ConversationEnded { person });
            }
        }
        if fight && !self.people[person.index()].in_party {
            events.extend(self.begin_fight(FightCause::Dialogue { person }, &[person])?);
        }
        Ok(events)
    }

    /// Runs the actions of a dialogue choice in order for the NPC `npc`. All
    /// of them take effect, or none: they run on a copy of the world, which
    /// replaces this one only when every action succeeded.
    pub(crate) fn apply_actions(
        &mut self,
        npc: Option<PersonId>,
        actions: &[Action],
    ) -> Result<Vec<Event>, CommandError> {
        let mut trial = self.clone();
        let mut events = Vec::new();
        for action in actions {
            events.extend(
                trial
                    .apply_action(npc, action)
                    .map_err(|error| CommandError::ActionFailed(error.to_string()))?,
            );
        }
        *self = trial;
        Ok(events)
    }

    fn apply_action(
        &mut self,
        speaker: Option<PersonId>,
        action: &Action,
    ) -> Result<Vec<Event>, CommandError> {
        let npc = || speaker.ok_or(CommandError::NoSpeaker);
        let someone = |world: &World, key: &Option<String>| match key {
            Some(key) => world
                .person_by_key(key)
                .ok_or_else(|| CommandError::UnknownPersonKey(key.clone())),
            None => npc(),
        };
        match action {
            Action::StartQuest(quest) => self.start_quest(quest),
            Action::SetQuestStage { quest, stage } => self.set_quest_stage(quest, stage),
            Action::RevealQuest(quest) => self.reveal_quest(quest),
            Action::FailQuest(quest) => {
                if !self.quest_running(quest) {
                    return Err(CommandError::QuestNotStarted(quest.clone()));
                }
                let mut events = self.leave_stage(quest);
                events.extend(self.end_quest(quest, Outcome::Failed, None));
                Ok(events)
            }
            Action::Signal { quest, name } => Ok(vec![Event::QuestSignal {
                quest: quest.clone(),
                name: name.clone(),
            }]),
            Action::AddTopic { person, topic } => {
                let id = someone(self, person)?;
                if self.topic_of(id, topic).is_none() {
                    return Err(CommandError::UnknownTopic(topic.clone()));
                }
                Ok(self.attach_topic(id, topic))
            }
            Action::RemoveTopic { person, topic } => {
                let id = someone(self, person)?;
                Ok(self.detach_topic(id, topic))
            }
            Action::JoinFaction { faction, role } => {
                self.join_faction(faction.clone(), role.clone())
            }
            Action::LeaveFaction(faction) => self.leave_faction(faction.clone()),
            Action::ChangeAttitude(by) => {
                let npc = npc()?;
                let current = self.standing(npc).ok_or(CommandError::NoAttitude)?.attitude;
                let index = (i64::from(current) + i64::from(*by))
                    .clamp(i64::from(MIN_ATTITUDE), i64::from(MAX_ATTITUDE));
                self.set_attitude(npc, index as u32)
            }
            Action::SetAttitude(index) => self.set_attitude(npc()?, *index),
            Action::AssignRole { faction, role } => {
                self.assign_role(faction.clone(), role.clone(), npc()?)
            }
            Action::RemoveRole { faction, role } => {
                self.remove_role(faction.clone(), role.clone(), npc()?)
            }
            Action::RecordCrime { kind } => {
                let offender = self.player_id().ok_or(CommandError::NoPlayer)?;
                self.record_crime(CrimeReport {
                    kind: kind.clone(),
                    offender,
                    victim: speaker,
                    place: Some(self.party_at),
                })
            }
            Action::PardonCrimes(faction) => {
                let Some(player) = self.player_id() else {
                    return Ok(Vec::new());
                };
                let tree: std::collections::BTreeSet<FactionId> =
                    self.subtree_of(faction).into_iter().collect();
                let open: Vec<CrimeId> = self
                    .crimes
                    .iter()
                    .filter(|c| {
                        c.status == CrimeStatus::Open
                            && c.offender == player
                            && tree.contains(&c.faction)
                    })
                    .map(|c| c.id)
                    .collect();
                let mut events = Vec::new();
                for id in open {
                    events.extend(self.resolve_crime(id, CrimeStatus::Pardoned)?);
                }
                Ok(events)
            }
            Action::ChangeHostility { from, toward, by } => {
                let current = self.base_hostility_toward(from, toward);
                let index = (i64::from(current) + i64::from(*by))
                    .clamp(i64::from(MIN_HOSTILITY), i64::from(MAX_HOSTILITY));
                self.set_hostility(from.clone(), toward.clone(), index as u32)
            }
            Action::GiveItem { count: 0, .. } | Action::TakeItem { count: 0, .. } => Ok(vec![]),
            Action::GiveItem { item, count } => {
                let npc = npc()?;
                let player = self.player_index()?;
                self.move_item(npc.index(), player, item, *count)?;
                Ok(vec![Event::ItemGiven {
                    person: npc,
                    item: item.clone(),
                    count: *count,
                }])
            }
            Action::TakeItem { item, count } => {
                let npc = npc()?;
                let player = self.player_index()?;
                self.move_item(player, npc.index(), item, *count)?;
                Ok(vec![Event::ItemTaken {
                    person: npc,
                    item: item.clone(),
                    count: *count,
                }])
            }
            Action::GrantItem(item) => {
                let player = self.player_index()?;
                let event = Event::ItemGranted {
                    item: item.name.clone(),
                    count: item.count,
                };
                self.sheet_mut(player)?.carry(item.clone());
                Ok(vec![event])
            }
            // The NPC stands where the party does, or they could not be
            // talked to, so only `recruitable` needs setting aside.
            Action::Recruit => self.join(npc()?, true),
            Action::Dismiss => self.dismiss(npc()?),
            Action::SetRecruitable(recruitable) => {
                let npc = npc()?;
                self.people
                    .get_mut(npc.index())
                    .ok_or(CommandError::UnknownPerson(npc))?
                    .recruitable = *recruitable;
                Ok(vec![Event::RecruitableChanged {
                    person: npc,
                    recruitable: *recruitable,
                }])
            }
            Action::SetFlag(flag) => {
                self.flags.insert(flag.clone());
                Ok(vec![Event::FlagSet { flag: flag.clone() }])
            }
            Action::ClearFlag(flag) => {
                self.flags.remove(flag);
                Ok(vec![Event::FlagCleared { flag: flag.clone() }])
            }
            Action::WriteJournal(text) => self.write_journal(text.clone()),
            Action::Reveal(knowledge) => {
                let source = match speaker {
                    Some(person) => RevealSource::Dialogue { person },
                    None => RevealSource::Direct,
                };
                self.learn(knowledge, source)
            }
            // COMBAT: combat is not built yet, so this only says it began.
            Action::StartCombat => Ok(vec![Event::CombatStarted { person: npc()? }]),
        }
    }

    /// The sheet of the person at `index`.
    fn sheet_mut(&mut self, index: usize) -> Result<&mut Character, CommandError> {
        self.people
            .get_mut(index)
            .and_then(|person| person.sheet.as_mut())
            .ok_or(CommandError::NoAttitude)
    }

    /// Moves `count` of the item called `name` from the pack of the person
    /// at `from` to the pack of the person at `to`. The moved items keep
    /// the stack's weight, value and effects.
    fn move_item(
        &mut self,
        from: usize,
        to: usize,
        name: &str,
        count: u32,
    ) -> Result<(), CommandError> {
        let giver = self.sheet_mut(from)?;
        let held = giver
            .inventory
            .iter()
            .filter(|item| item.name == name)
            .fold(0u32, |sum, item| sum.saturating_add(item.count));
        if held < count {
            return Err(CommandError::NotCarrying(name.to_string()));
        }
        let Some(mut moved) = giver
            .inventory
            .iter()
            .find(|item| item.name == name)
            .cloned()
        else {
            // A count of zero of something the pack does not hold moves nothing.
            return Ok(());
        };
        moved.count = count;
        let mut left = count;
        for stack in giver.inventory.iter_mut().filter(|item| item.name == name) {
            let taken = stack.count.min(left);
            stack.count -= taken;
            left -= taken;
        }
        giver.inventory.retain(|item| item.count > 0);
        self.sheet_mut(to)?.carry(moved);
        Ok(())
    }

    fn end_conversation(&mut self) -> Result<Vec<Event>, CommandError> {
        let person = self
            .conversation
            .take()
            .ok_or(CommandError::NotInConversation)?;
        self.conversation_node = None;
        self.conversation_hub = None;
        Ok(vec![Event::ConversationEnded { person }])
    }

    fn recruit(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        self.join(id, false)
    }

    /// Takes `id` into the party. `anyway` skips the check that they are
    /// recruitable, for the dialogue action. What joining overwrites is set
    /// aside for [`World::dismiss`], and a dismissed mark is cleared.
    fn join(&mut self, id: PersonId, anyway: bool) -> Result<Vec<Event>, CommandError> {
        let at = self.party_at;
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.in_party {
            return Err(CommandError::AlreadyInParty);
        }
        if self.current_site_of(person).map(|(place, _)| place) != Some(at) {
            return Err(CommandError::NotHere);
        }
        if !anyway && !person.recruitable {
            return Err(CommandError::NotRecruitable);
        }
        self.npc_walks.remove(&id);
        let person = &mut self.people[id.index()];
        person.before_joining = Some(BeforeJoining {
            role: person.sheet.as_ref().map(|sheet| sheet.role),
            primary: person.sheet.as_ref().map(|sheet| sheet.primary.clone()),
            secondary: person
                .sheet
                .as_ref()
                .map(|sheet| sheet.secondary.clone())
                .unwrap_or_default(),
            recruitable: person.recruitable,
            at: person.at,
            site: person.site,
        });
        person.dismissed = false;
        person.stay = None;
        person.homeward = None;
        person.in_party = true;
        person.recruitable = false;
        if let Some(sheet) = &mut person.sheet {
            let attitude = sheet
                .role
                .attitude()
                .unwrap_or(crate::character::BASE_ATTITUDE);
            sheet.role = Role::Npc {
                follower: true,
                attitude,
            };
            sheet.adopt_player_faction();
        }
        Ok(vec![Event::Recruited {
            person: id,
            at,
            on: self.date,
        }])
    }

    /// Sends the follower `id` away, through the dialogue action only.
    ///
    /// They leave the party and are marked dismissed. What joining set aside
    /// comes back: whether they were a follower (their attitude stays as it
    /// is now), their factions, whether they were recruitable, and their
    /// stored post. Their schedule was kept while they followed. They stay
    /// where they were dismissed until its span next changes. Someone who
    /// followed from the start has nothing set aside, so they only stop
    /// following.
    fn dismiss(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        if !person.in_party {
            return Err(CommandError::NotFollowing);
        }
        let (at, site) = (self.party_at, self.party_site);
        let (hour, minute) = (self.absolute_hour(), self.absolute_minute());

        let person = &mut self.people[id.index()];
        person.in_party = false;
        person.dismissed = true;
        let before = person.before_joining.take();
        if let Some(sheet) = &mut person.sheet {
            let attitude = sheet
                .role
                .attitude()
                .unwrap_or(crate::character::BASE_ATTITUDE);
            let follower = before
                .as_ref()
                .and_then(|before| before.role)
                .is_some_and(|role| role.is_follower());
            sheet.role = Role::Npc { follower, attitude };
            if let Some(before) = &before {
                if let Some(primary) = &before.primary {
                    sheet.primary = primary.clone();
                }
                sheet.secondary = before.secondary.clone();
            }
        }
        match before {
            Some(before) => {
                person.recruitable = before.recruitable;
                person.at = before.at;
                person.site = before.site;
            }
            None => {
                person.at = at;
                person.site = site;
            }
        }
        // Home is where the schedule has them now (the end of the road, if
        // it has them travelling), or else the post just given back.
        let (home, home_site) = match person.schedule.at(hour) {
            Some(whereabouts) => match whereabouts.on_the_road {
                Some(leg) => (leg.to, None),
                None => (whereabouts.place, whereabouts.site),
            },
            None => (person.at, person.site),
        };
        person.stay = None;
        person.homeward = Some(Homeward {
            from: at,
            from_site: site,
            to: home,
            to_site: home_site,
            since: minute,
        });
        Ok(vec![Event::Dismissed {
            person: id,
            at,
            home,
            on: self.date,
        }])
    }

    fn travel(&mut self, to: PlaceId, ordered: GameMinutes) -> Result<Vec<Event>, CommandError> {
        if ordered.is_zero() {
            return Err(CommandError::NoHours);
        }
        let (journey, starting) = self.journey_toward(to, false)?;
        let left = journey.length - journey.walked;
        let mode = self.travel_mode;
        // The order stops at the destination, so it is never longer than the
        // time the rest of the road takes in this mode.
        let time = ordered.min(mode.time_for(Terrain::Road, left));
        if time.is_zero() {
            return Err(CommandError::AlreadyThere);
        }
        self.go_along(journey, starting, time, left)
    }

    /// Walks the road toward `to` until `target` of it is walked (C2 step
    /// 35): [`Command::WalkRoad`].
    fn walk_road(&mut self, to: PlaceId, target: Distance) -> Result<Vec<Event>, CommandError> {
        if self.travel_mode != TravelMode::OnFoot {
            return Err(CommandError::NotOnFoot);
        }
        let (journey, starting) = self.journey_toward(to, true)?;
        if target > journey.length || target < journey.walked {
            return Err(CommandError::NotAlongRoad);
        }
        if target == journey.walked {
            if !starting {
                if target == journey.length {
                    // Turned around at the very start of the road: back
                    // through the gate, with no distance to cover.
                    return self.go_along(journey, false, GameMinutes::new(0), Distance::ZERO);
                }
                return Err(CommandError::AlreadyThere);
            }
            // Out through the gate onto the road, no distance yet.
            let mut events = self.set_out(&journey)?;
            if self.town_walk.is_some() {
                return Ok(events);
            }
            self.party_site = None;
            self.party_pos = None;
            self.journey = Some(journey);
            events.push(Event::Departed {
                from: journey.from,
                to: journey.to,
                on: self.date,
            });
            return Ok(events);
        }
        let distance = target - journey.walked;
        let time = self.travel_mode.time_for(Terrain::Road, distance);
        self.go_along(journey, starting, time, distance)
    }

    /// Steps off the road, or on across country (C2 step 36):
    /// [`Command::StepOffRoad`].
    fn step_off_road(
        &mut self,
        cell: crate::space::WorldCell,
        quarters: u32,
        terrain: Terrain,
    ) -> Result<Vec<Event>, CommandError> {
        if self.travel_mode != TravelMode::OnFoot {
            return Err(CommandError::NotOnFoot);
        }
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let per_minute = crate::offroad::QUARTERS_PER_MINUTE;
        let mut off = match (self.off_road, self.journey) {
            (Some(off), _) => off,
            (None, Some(journey)) => crate::world::OffRoad {
                cell,
                left: journey,
                carry: 0,
                last_encounter_roll: journey.last_encounter_roll,
            },
            (None, None) => return Err(CommandError::NotOnARoad),
        };
        let total = off.carry + quarters;
        let minutes = total / per_minute;
        let activity = Activity::Travel {
            mode: TravelMode::OnFoot,
            terrain,
        };
        if !self.can_afford_fatigue(activity, minutes) {
            return Err(CommandError::TooTired);
        }
        off.cell = cell;
        off.carry = total % per_minute;
        self.journey = None;
        self.off_road = Some(off);
        self.activity = activity;
        let moved = self.advance(minutes, AdvanceKind::Pass);
        self.activity = Activity::Idle;
        Ok(moved.events)
    }

    /// Back onto the road the party stepped off: [`Command::ReturnToRoad`].
    fn return_to_road(&mut self, walked: Distance) -> Result<Vec<Event>, CommandError> {
        let off = self.off_road.ok_or(CommandError::NotOffRoad)?;
        if walked >= off.left.length {
            return Err(CommandError::NotAlongRoad);
        }
        self.journey = Some(Journey {
            walked,
            last_encounter_roll: off.last_encounter_roll,
            ..off.left
        });
        self.off_road = None;
        Ok(Vec::new())
    }

    /// The journey an order toward `to` walks: the one under way, or a new
    /// one from the party's place, and whether it is new. With `turn`, an
    /// order toward the place the journey set out from turns it around.
    /// Nothing is changed.
    fn journey_toward(&self, to: PlaceId, turn: bool) -> Result<(Journey, bool), CommandError> {
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        if self.place(to).is_none() {
            return Err(CommandError::UnknownPlace(to));
        }
        if let Some(journey) = self.journey {
            if journey.to == to {
                return Ok((journey, false));
            }
            if turn && journey.from == to {
                return Ok((
                    Journey {
                        from: journey.to,
                        to: journey.from,
                        walked: journey.length - journey.walked,
                        ..journey
                    },
                    false,
                ));
            }
            return Err(CommandError::OnTheRoad);
        }
        let here = self.party_at;
        if here == to {
            return Err(CommandError::AlreadyThere);
        }
        // `Road` is `Copy`, so this takes a copy and stops borrowing `self`.
        let road = *self
            .road_between(here, to)
            .ok_or(CommandError::NoRoad { from: here, to })?;
        // ASSUMPTION: only setting out is checked; a crossing that
        // closes while the party is on the road does not stop it yet.
        if let Some(closed) = self
            .crossings_on(here, to)
            .find(|crossing| !crossing.open_to(self.travel_mode))
        {
            return Err(CommandError::CrossingClosed(closed.key.clone()));
        }
        Ok((
            Journey {
                from: here,
                to,
                length: road.length,
                walked: Distance::ZERO,
                encounter_chance: road.encounter_chance,
                last_encounter_roll: None,
            },
            true,
        ))
    }

    /// Before a journey sets out: walks the party, in game time, to the
    /// gate of its town that faces the road, if it is not standing there
    /// (Casimir, 10 Dec 2026: travel starts only from a gate or a road
    /// cell). In a place with no grid, or with no gate on the road's side,
    /// the party sets out from where it is.
    fn set_out(&mut self, journey: &Journey) -> Result<Vec<Event>, CommandError> {
        let to_key = self.place(journey.to).map(|place| place.key.clone());
        let Some(place) = self.place(journey.from) else {
            return Ok(Vec::new());
        };
        let Some(grid) = place.grid.as_ref() else {
            return Ok(Vec::new());
        };
        let Some(gate) = place.gate_for(to_key.as_deref()) else {
            return Ok(Vec::new());
        };
        let Some(gate_cell) = place.site_cell(gate) else {
            return Ok(Vec::new());
        };
        let Some(start) = self.party_cell() else {
            return Ok(Vec::new());
        };
        if start == gate_cell && self.town_walk.is_none() {
            return Ok(Vec::new());
        }
        let path = grid
            .path(start, gate_cell)
            .ok_or(CommandError::Unreachable)?;
        let walk = TownWalk {
            path,
            walked: 0,
            from: match &self.town_walk {
                Some(walk) => walk.from,
                None => self.party_site,
            },
            to: Some(gate),
            carry: 0,
        };
        let minutes = walk_minutes(walk.steps());
        self.town_walk = Some(walk);
        self.party_site = None;
        self.party_pos = Some(CellPos::at_cell(start));
        if minutes == 0 {
            return Ok(self.finish_town_walk());
        }
        Ok(self.advance(minutes, AdvanceKind::Spend).events)
    }

    /// Moves the party along `journey` for `time`, at most `limit` further:
    /// sets out first if the journey is new, then spends the time with
    /// fatigue by the minute, and arrives if the road's end is reached. A
    /// road encounter stops it early.
    fn go_along(
        &mut self,
        journey: Journey,
        starting: bool,
        time: GameMinutes,
        limit: Distance,
    ) -> Result<Vec<Event>, CommandError> {
        let mode = self.travel_mode;
        let activity = Activity::Travel {
            mode,
            terrain: Terrain::Road,
        };
        if !self.can_afford_fatigue(activity, time.minutes()) {
            return Err(CommandError::TooTired);
        }
        let Journey {
            from,
            to,
            length,
            walked,
            ..
        } = journey;

        let mut events = Vec::new();
        if starting {
            events.extend(self.set_out(&journey)?);
            if self.town_walk.is_some() {
                // Something stopped the walk to the gate; the party has not
                // set out.
                return Ok(events);
            }
            events.push(Event::Departed {
                from,
                to,
                on: self.date,
            });
            self.party_site = None;
            self.party_pos = None;
            self.town_walk = None;
        }
        // The journey is stored before the clock moves, so the pause hook
        // can see the road this order is walking.
        self.journey = Some(journey);

        // Fatigue accrues by the minute while the clock moves, so a pause
        // that stops the order early pays only for the minutes travelled.
        self.activity = activity;
        let moved = self.advance(time.minutes(), AdvanceKind::Pass);
        self.activity = Activity::Idle;
        let spent_time = GameMinutes::new(moved.minutes);
        let fatigue = self.member_fatigue();
        events.extend(moved.events);

        let distance = mode.distance_in(Terrain::Road, spent_time).min(limit);
        let walked = walked + distance;
        let left = length - walked;
        events.push(Event::Traveled {
            from,
            to,
            distance,
            left,
            time: spent_time,
            on: self.date,
            hour: self.hour,
            minute: self.minute,
            fatigue,
        });

        if !left.is_zero() {
            if let Some(journey) = self.journey.as_mut() {
                journey.walked = walked;
            }
            return Ok(events);
        }

        self.journey = None;
        self.party_at = to;
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            person.at = to;
        }
        events.push(Event::Arrived {
            at: to,
            on: self.date,
        });
        let from_key = self.place(from).map(|place| place.key.clone());
        self.party_site = self
            .place(to)
            .and_then(|place| place.gate_for(from_key.as_deref()));
        self.party_pos = self.party_cell().map(CellPos::at_cell);
        if let Some(gate) = self.party_site {
            events.push(Event::EnteredBy {
                at: to,
                gate,
                on: self.date,
            });
        }
        for person in self.recruit_offers() {
            events.push(Event::RecruitOffered {
                person,
                at: to,
                on: self.date,
            });
        }
        Ok(events)
    }

    fn set_schedule(
        &mut self,
        id: PersonId,
        schedule: Schedule,
    ) -> Result<Vec<Event>, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        for span in &schedule.spans {
            if span.hours == 0 {
                return Err(CommandError::EmptySpan);
            }
            let place = self
                .place(span.whereabouts.place)
                .ok_or(CommandError::UnknownPlace(span.whereabouts.place))?;
            if let Some(site) = span.whereabouts.site {
                if place.site(site).is_none() {
                    return Err(CommandError::UnknownSite(site));
                }
            }
            if let Some(road) = span.whereabouts.on_the_road {
                if self.place(road.from).is_none() {
                    return Err(CommandError::UnknownPlace(road.from));
                }
                if self.place(road.to).is_none() {
                    return Err(CommandError::UnknownPlace(road.to));
                }
                if self.road_between(road.from, road.to).is_none() {
                    return Err(CommandError::NoRoadForLeg {
                        from: road.from,
                        to: road.to,
                    });
                }
                if span.whereabouts.place != road.to {
                    return Err(CommandError::LegNotToPlace);
                }
                if span.whereabouts.site.is_some() {
                    return Err(CommandError::SiteOnTheRoad);
                }
            }
        }
        self.people[id.index()].schedule = schedule;
        // They are wherever the new schedule says, so a walk under the old
        // one ends.
        self.npc_walks.remove(&id);
        Ok(vec![Event::ScheduleChanged { person: id }])
    }

    /// The one place the date, hour, or minute changes.
    ///
    /// `minutes` is how far the caller asked the clock to move.
    /// [`AdvanceKind::Elapsed`] does nothing in turn-based mode, and nothing
    /// while the clock is paused. [`AdvanceKind::Spend`] and
    /// [`AdvanceKind::Pass`] always spend time. A pass on the road stops at a
    /// road encounter and does not spend the rest. [`World::pause_hook`] is
    /// where a later event stops this same function.
    ///
    /// Every minute that moves also walks the party along the town walk in
    /// progress, [`WALK_CELLS_PER_MINUTE`] cells a minute, and finishes the
    /// walk with [`Event::Walked`] or [`Event::ReachedCell`] when it arrives.
    /// NPCs walking across a town move at the same pace, and on each new
    /// hour the NPCs whose schedule moves them to another site set off.
    pub fn advance(&mut self, minutes: u32, kind: AdvanceKind) -> ClockAdvance {
        if minutes == 0 || self.elapsed_is_idle(kind) {
            return ClockAdvance {
                minutes: 0,
                events: Vec::new(),
                stopped: false,
            };
        }
        if matches!(kind, AdvanceKind::Spend | AdvanceKind::Pass) {
            self.clock_paused = false;
        }

        let mut left = minutes;
        let mut moved = 0;
        let mut events = Vec::new();
        let mut stopped = false;
        while left > 0 {
            let step = self.minutes_before_pause_check(kind, left);
            self.pass_minutes(step, &mut events);
            moved += step;
            left -= step;
            if let Some(event) = self.pause_hook(kind) {
                let met = match &event {
                    Event::RoadEncounter { from, to, .. } => {
                        self.road_mobs(u64::from(from.0), u64::from(to.0))
                    }
                    _ => None,
                };
                events.push(event);
                self.clock_paused = true;
                stopped = true;
                if let Some((def, count)) = met {
                    events.push(Event::MobsMet {
                        mob: def.id.clone(),
                        count,
                        hostile: def.hostile,
                    });
                    if def.hostile {
                        let cause = FightCause::Encounter {
                            mob: def.id.clone(),
                        };
                        if let Ok(began) = self.begin_mob_fight(cause, def, Some(count)) {
                            events.extend(began);
                        }
                    }
                }
                break;
            }
            // A haunting spirit that has come back attacks once the night
            // is over (combat spec 9.1).
            if let Some(attack) = self.haunt_attack() {
                events.extend(attack);
                self.clock_paused = true;
                stopped = true;
                break;
            }
        }
        if !self.in_command {
            let more = self.run_quests(&events);
            events.extend(more);
        }
        ClockAdvance {
            minutes: moved,
            events,
            stopped,
        }
    }

    /// True when this call is passive time that the mode or the pause ignores.
    fn elapsed_is_idle(&self, kind: AdvanceKind) -> bool {
        match kind {
            AdvanceKind::Elapsed => self.time_mode != TimeMode::RealTime || self.clock_paused,
            AdvanceKind::Spend | AdvanceKind::Pass => false,
        }
    }

    /// How many of the next `within` minutes to move before [`World::pause_hook`].
    ///
    /// On a road, travel and wait check at midnight, which is once for each
    /// calendar day the order spends there. A later event can stop sooner by
    /// returning a smaller step from here.
    fn minutes_before_pause_check(&self, kind: AdvanceKind, within: u32) -> u32 {
        let on_the_road = match kind {
            AdvanceKind::Pass => self.journey.is_some() || self.off_road.is_some(),
            AdvanceKind::Elapsed | AdvanceKind::Spend => false,
        };
        if on_the_road {
            within.min(self.minutes_until_midnight())
        } else {
            within
        }
    }

    /// An event that needs the player at the current moment, if one is due.
    ///
    /// A road encounter during travel or wait is the one event that stops the
    /// clock today. A later event stops this same function by returning here.
    fn pause_hook(&mut self, kind: AdvanceKind) -> Option<Event> {
        if let Some(event) = self.road_encounter_pause(kind) {
            return Some(event);
        }
        None
    }

    /// Once for each calendar day a travel or wait spends on the road.
    fn road_encounter_pause(&mut self, kind: AdvanceKind) -> Option<Event> {
        match kind {
            AdvanceKind::Pass => {}
            AdvanceKind::Elapsed | AdvanceKind::Spend => return None,
        }
        if let Some(off) = self.off_road {
            // Off the road (C2 step 36): the same one roll a day, at the
            // off-road chance. ASSUMPTION: it is reported as an encounter
            // on the road the party left, until Fauna's biome tables.
            if off.last_encounter_roll == Some(self.date) {
                return None;
            }
            if let Some(o) = self.off_road.as_mut() {
                o.last_encounter_roll = Some(self.date);
            }
            return self
                .road_encounter_roll(
                    u64::from(off.left.from.0),
                    u64::from(off.left.to.0),
                    crate::offroad::OFF_ROAD_ENCOUNTER_CHANCE,
                )
                .then_some(Event::RoadEncounter {
                    from: off.left.from,
                    to: off.left.to,
                    on: self.date,
                });
        }
        let journey = self.journey?;
        if journey.last_encounter_roll == Some(self.date) {
            return None;
        }
        if let Some(j) = self.journey.as_mut() {
            j.last_encounter_roll = Some(self.date);
        }
        if self.road_encounter_roll(
            u64::from(journey.from.0),
            u64::from(journey.to.0),
            journey.encounter_chance,
        ) {
            Some(Event::RoadEncounter {
                from: journey.from,
                to: journey.to,
                on: self.date,
            })
        } else {
            None
        }
    }

    /// Adds minutes to the clock. Crossing 60 rolls the hour. Crossing 24
    /// hours rolls the date and records [`Event::DayPassed`]. Reaching noon
    /// turns the sky to the coming night. Callers do not bump the date or the
    /// hour themselves.
    fn add_minutes(&mut self, minutes: u32, events: &mut Vec<Event>) {
        if minutes == 0 {
            return;
        }
        let day = u64::from(HOURS_PER_DAY) * u64::from(MINUTES_PER_HOUR);
        let now = u64::from(self.hour) * u64::from(MINUTES_PER_HOUR) + u64::from(self.minute);
        let total = now + u64::from(minutes);
        for _ in 0..noons_crossed(now, total) {
            self.sky.turn();
        }
        let days = (total / day) as u32;
        let rest = total % day;
        self.hour = (rest / u64::from(MINUTES_PER_HOUR)) as u32;
        self.minute = (rest % u64::from(MINUTES_PER_HOUR)) as u32;
        for _ in 0..days {
            self.date = self.date.next_day();
            events.push(Event::DayPassed { date: self.date });
            self.heal_wounds(1, false, events);
            self.count_mountain_night();
        }
        self.spoil_carcasses(events);
    }

    fn walk(&mut self, to: SiteId) -> Result<Vec<Event>, CommandError> {
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let at = self.party_at;
        let place = self.place(at).ok_or(CommandError::UnknownPlace(at))?;
        if place.sites.is_empty() {
            return Err(CommandError::NowhereToWalk);
        }
        if place.site(to).is_none() {
            return Err(CommandError::UnknownSite(to));
        }
        if let Some(cell) = place.site_cell(to) {
            return self.walk_across(cell, Some(to));
        }
        let from = self.party_site;
        if from == Some(to) {
            return Err(CommandError::AlreadyThere);
        }
        // ASSUMPTION: in a place with no town grid there is no distance to
        // walk, so walking between its sites takes no time on the calendar.
        self.party_site = Some(to);
        Ok(vec![Event::Walked {
            at,
            from,
            to,
            on: self.date,
        }])
    }

    fn move_to(&mut self, cell: (u32, u32)) -> Result<Vec<Event>, CommandError> {
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let at = self.party_at;
        let place = self.place(at).ok_or(CommandError::UnknownPlace(at))?;
        if place.grid.is_none() {
            return Err(CommandError::NoTownGrid);
        }
        self.walk_across(cell, None)
    }

    /// Sets the party walking across the town grid to `cell`. `site` is the
    /// site the walk was ordered to; with none, the site on the cell, if any.
    ///
    /// Turn-based, the walk's minutes are spent here and the party arrives.
    /// In real time the walk is left for [`World::advance`] to carry out.
    fn walk_across(
        &mut self,
        cell: (u32, u32),
        site: Option<SiteId>,
    ) -> Result<Vec<Event>, CommandError> {
        let at = self.party_at;
        let place = self.place(at).ok_or(CommandError::UnknownPlace(at))?;
        let grid = place.grid.as_ref().ok_or(CommandError::NoTownGrid)?;
        if cell.0 >= grid.width() || cell.1 >= grid.depth() {
            return Err(CommandError::OffGrid);
        }
        if !grid.walkable(cell.0, cell.1) {
            return Err(CommandError::NotWalkable);
        }
        let start = self
            .party_cell()
            .or_else(|| place.gate_for(None).and_then(|gate| place.site_cell(gate)))
            .ok_or(CommandError::Unreachable)?;
        if start == cell && self.town_walk.is_none() {
            return Err(CommandError::AlreadyThere);
        }
        let path = grid.path(start, cell).ok_or(CommandError::Unreachable)?;
        let to = site.or_else(|| place.site_at_cell(cell));
        let from = match &self.town_walk {
            Some(walk) => walk.from,
            None => self.party_site,
        };

        let walk = TownWalk {
            path,
            walked: 0,
            from,
            to,
            carry: 0,
        };
        let cells = walk.steps();
        let minutes = walk_minutes(cells);
        self.town_walk = Some(walk);
        self.party_site = None;
        self.party_pos = Some(CellPos::at_cell(start));
        if cells == 0 {
            return Ok(self.finish_town_walk());
        }
        match self.time_mode {
            TimeMode::TurnBased => Ok(self.advance(minutes, AdvanceKind::Spend).events),
            TimeMode::RealTime => Ok(vec![Event::WalkStarted {
                at,
                to: cell,
                cells,
                minutes,
            }]),
        }
    }

    /// Moves the clock `minutes`, at most to the next hour at a time, and
    /// everyone walking in a town with it. On each new hour the NPCs whose
    /// schedule now puts them at another site set off for it. Splitting at
    /// the hours adds no pause checks and draws no random numbers.
    fn pass_minutes(&mut self, minutes: u32, events: &mut Vec<Event>) {
        // If real-time seconds already finished a town walk earlier in this
        // minute, charge that minute's walking fatigue before clearing it.
        if std::mem::take(&mut self.walked_this_minute) && self.town_walk.is_none() {
            self.accrue_fatigue(
                Activity::Travel {
                    mode: TravelMode::OnFoot,
                    terrain: Terrain::Road,
                },
                1,
            );
        }
        let mut left = minutes;
        while left > 0 {
            let chunk = left.min(MINUTES_PER_HOUR - self.minute);
            self.add_minutes(chunk, events);
            self.accrue_fatigue(self.activity, chunk);
            // Walking across a town is walking: on foot, as on a road.
            let walking = self.town_walk_minutes_left().min(chunk);
            self.accrue_fatigue(
                Activity::Travel {
                    mode: TravelMode::OnFoot,
                    terrain: Terrain::Road,
                },
                walking,
            );
            self.walk_for(chunk, events);
            self.npcs_walk_for(chunk);
            left -= chunk;
            if self.minute == 0 {
                self.start_npc_walks();
            }
        }
    }

    /// Real time to the second: moves the clock `seconds` game seconds,
    /// already scaled by the host, and every town walk with it, second by
    /// second. Each time the seconds make a minute, the minute passes as
    /// [`World::advance`] would pass it, except that the walking in it was
    /// done already: the party's fatigue for the minute, and the NPCs who
    /// set off on a new hour.
    ///
    /// Like [`AdvanceKind::Elapsed`], this does nothing in turn-based mode
    /// or while the clock is paused. Seconds split over many calls make the
    /// same world as the same seconds in one call.
    pub fn advance_seconds(&mut self, seconds: u32) -> ClockAdvance {
        let mut events = Vec::new();
        let mut minutes = 0;
        if self.elapsed_is_idle(AdvanceKind::Elapsed) {
            return ClockAdvance {
                minutes,
                events,
                stopped: false,
            };
        }
        let mut left = seconds;
        while left > 0 {
            // Up to the end of this minute. A save that holds a second past
            // the minute still ends it on the next second.
            let room = SECONDS_PER_MINUTE.saturating_sub(self.second).max(1);
            let chunk = left.min(room);
            self.walk_seconds(chunk, &mut events);
            self.second += chunk;
            left -= chunk;
            if self.second >= SECONDS_PER_MINUTE {
                self.second = 0;
                self.end_walked_minute(&mut events);
                minutes += 1;
            }
        }
        if !self.in_command && (minutes > 0 || !events.is_empty()) {
            let more = self.run_quests(&events);
            events.extend(more);
        }
        ClockAdvance {
            minutes,
            events,
            stopped: false,
        }
    }

    /// Moves the party's town walk and every NPC's `seconds` along, and
    /// finishes the party's walk when it arrives.
    fn walk_seconds(&mut self, seconds: u32, events: &mut Vec<Event>) {
        if let Some(walk) = self.town_walk.as_mut() {
            walk.walk_seconds(seconds);
            self.party_pos = Some(walk.position());
            self.walked_this_minute = true;
            if walk.walked >= walk.length() {
                events.extend(self.finish_town_walk());
            }
        }
        self.npc_walks.retain(|_, walk| {
            walk.walk_seconds(seconds);
            walk.walked < walk.length()
        });
    }

    /// The end of a minute counted second by second: the clock, the
    /// party's fatigue for the minute, a minute of walking if the party
    /// walked in it, and on a new hour the NPCs who set off.
    fn end_walked_minute(&mut self, events: &mut Vec<Event>) {
        self.add_minutes(1, events);
        self.accrue_fatigue(self.activity, 1);
        let walking = u32::from(std::mem::take(&mut self.walked_this_minute));
        self.accrue_fatigue(
            Activity::Travel {
                mode: TravelMode::OnFoot,
                terrain: Terrain::Road,
            },
            walking,
        );
        if self.minute == 0 {
            self.start_npc_walks();
        }
    }

    /// Whole game minutes the party's town walk still needs, rounded up.
    fn town_walk_minutes_left(&self) -> u32 {
        let pace = WALK_CELLS_PER_MINUTE * SUBCELLS_PER_CELL as u32;
        self.town_walk
            .as_ref()
            .map_or(0, |walk| (walk.length() - walk.walked).div_ceil(pace))
    }

    /// Moves every NPC walk `minutes` along and drops the walks that arrive.
    fn npcs_walk_for(&mut self, minutes: u32) {
        let pace = WALK_CELLS_PER_MINUTE * SUBCELLS_PER_CELL as u32;
        self.npc_walks.retain(|_, walk| {
            walk.walked = walk
                .walked
                .saturating_add(minutes.saturating_mul(pace))
                .min(walk.length());
            walk.walked < walk.length()
        });
    }

    /// On the hour: each NPC whose schedule has just moved them from one site
    /// to another in the same place with a grid walks there from where they
    /// stand. Any other change has no walk; they are simply there.
    fn start_npc_walks(&mut self) {
        let hour = self.absolute_hour();
        let Some(last_hour) = hour.checked_sub(1) else {
            return;
        };
        for index in 0..self.people.len() {
            let id = PersonId(index as u32);
            let person = &self.people[index];
            if person.in_party {
                self.npc_walks.remove(&id);
                continue;
            }
            let before = self.site_at_hour(person, last_hour);
            let after = self.site_at_hour(person, hour);
            if before == after {
                continue;
            }
            match self.npc_walk_between(id, before, after) {
                Some(walk) => {
                    self.npc_walks.insert(id, walk);
                }
                None => {
                    self.npc_walks.remove(&id);
                }
            }
        }
    }

    /// The walk for an NPC moved from `before` to `after`, when both are
    /// sites of one place with a grid and the two cells differ.
    fn npc_walk_between(
        &self,
        id: PersonId,
        before: Option<(PlaceId, Option<SiteId>)>,
        after: Option<(PlaceId, Option<SiteId>)>,
    ) -> Option<TownWalk> {
        let (Some((from_place, Some(from))), Some((at, Some(to)))) = (before, after) else {
            return None;
        };
        if from_place != at {
            return None;
        }
        let place = self.place(at)?;
        let grid = place.grid.as_ref()?;
        let start = match self.npc_walks.get(&id) {
            Some(walk) => walk.position().cell(),
            None => place.site_cell(from)?,
        };
        let path = grid.path(start, place.site_cell(to)?)?;
        (path.len() > 1).then_some(TownWalk {
            path,
            walked: 0,
            from: Some(from),
            to: Some(to),
            carry: 0,
        })
    }

    /// Moves the party `minutes` of walking along the town walk in progress,
    /// and finishes the walk when it reaches the end.
    fn walk_for(&mut self, minutes: u32, events: &mut Vec<Event>) {
        let Some(walk) = self.town_walk.as_mut() else {
            return;
        };
        let pace = WALK_CELLS_PER_MINUTE * SUBCELLS_PER_CELL as u32;
        walk.walked = walk
            .walked
            .saturating_add(minutes.saturating_mul(pace))
            .min(walk.length());
        self.party_pos = Some(walk.position());
        if walk.walked >= walk.length() {
            events.extend(self.finish_town_walk());
        }
    }

    /// Ends the town walk in progress on its last cell. Standing on a site's
    /// cell is standing at the site.
    fn finish_town_walk(&mut self) -> Vec<Event> {
        let Some(walk) = self.town_walk.take() else {
            return Vec::new();
        };
        let at = self.party_at;
        let cell = *walk.path.last().expect("a path holds both of its ends");
        self.party_pos = Some(CellPos::at_cell(cell));
        self.party_site = walk.to;
        match walk.to {
            Some(to) => vec![Event::Walked {
                at,
                from: walk.from,
                to,
                on: self.date,
            }],
            None => vec![Event::ReachedCell {
                at,
                cell,
                on: self.date,
            }],
        }
    }

    fn sleep(&mut self) -> Result<Vec<Event>, CommandError> {
        // A camped party sleeps in camp (Rest); a night at an inn would
        // leave the camp standing.
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let at = self.party_at;
        let site = self.party_site.ok_or(CommandError::NotAtAnInn)?;
        let kind = self
            .place(at)
            .and_then(|place| place.site(site))
            .map(|site| site.kind)
            .ok_or(CommandError::NotAtAnInn)?;
        let copper = match kind {
            SiteKind::Inn => INN_COPPER,
            SiteKind::Residence => 0,
            SiteKind::Gate
            | SiteKind::Temple
            | SiteKind::Nedia
            | SiteKind::Court
            | SiteKind::Palace
            | SiteKind::Market
            | SiteKind::Landmark => return Err(CommandError::NotAtAnInn),
        };
        if copper > 0 && self.party_holding(ItemType::Copper) < copper {
            return Err(CommandError::CannotAfford);
        }

        let spent = if copper > 0 {
            let (spent, effects) = self.party_spends(ItemType::Copper, copper);
            if !spent {
                return Err(CommandError::CannotAfford);
            }
            effects
        } else {
            Vec::new()
        };
        let on = self.date;
        let fatigue = self.restore_at_inn();
        let mut events = vec![Event::Slept {
            at,
            site,
            on,
            fatigue,
            copper,
        }];
        events.extend(spent);
        // A night in a bed heals wounds a day faster (combat spec 7).
        self.heal_wounds(1, true, &mut events);
        let moved = self.advance(hours_as_minutes(INN_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        Ok(events)
    }

    /// True when every party member who has a sheet can pay for `minutes`
    /// of `activity` without falling below zero.
    fn can_afford_fatigue(&self, activity: Activity, minutes: u32) -> bool {
        self.people
            .iter()
            .filter(|person| person.in_party)
            .filter_map(|person| person.sheet.as_ref())
            .all(|sheet| fatigue::cost(sheet.fatigue_carry, activity, minutes) <= sheet.fatigue)
    }

    /// Spends `minutes` of `activity` from every party member who has a
    /// sheet. Falling below 50 sets the road rest debt.
    fn accrue_fatigue(&mut self, activity: Activity, minutes: u32) {
        if minutes == 0 || activity.strain_per_minute() == 0 {
            return;
        }
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            let (left, carry) =
                fatigue::spend(sheet.fatigue, sheet.fatigue_carry, activity, minutes);
            sheet.fatigue = left;
            sheet.fatigue_carry = carry;
            if sheet.fatigue < ROAD_REST_CEILING {
                sheet.road_rest_debt = true;
            }
        }
    }

    fn restore_on_road(&mut self) -> Vec<MemberFatigue> {
        let mut fatigue = Vec::new();
        for (index, person) in self.people.iter_mut().enumerate() {
            if !person.in_party {
                continue;
            }
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            let current = sheet.fatigue;
            let night = recovered(CAMP_RECOVERY_PER_MINUTE, hours_as_minutes(REST_HOURS));
            let restored = current.saturating_add(night).min(BASE_FATIGUE);
            sheet.fatigue = if sheet.road_rest_debt {
                restored.min(ROAD_REST_CEILING.max(current))
            } else {
                restored
            };
            fatigue.push(MemberFatigue {
                person: PersonId(index as u32),
                fatigue: sheet.fatigue,
            });
        }
        fatigue
    }

    fn restore_at_inn(&mut self) -> Vec<MemberFatigue> {
        let mut fatigue = Vec::new();
        for (index, person) in self.people.iter_mut().enumerate() {
            if !person.in_party {
                continue;
            }
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            let night = recovered(INN_RECOVERY_PER_MINUTE, hours_as_minutes(INN_HOURS));
            let restored = if sheet.fatigue < ROAD_REST_CEILING {
                sheet.fatigue.saturating_add(night).max(ROAD_REST_CEILING)
            } else {
                sheet.fatigue.saturating_add(night)
            };
            sheet.fatigue = restored.min(BASE_FATIGUE);
            sheet.road_rest_debt = false;
            fatigue.push(MemberFatigue {
                person: PersonId(index as u32),
                fatigue: sheet.fatigue,
            });
        }
        fatigue
    }

    fn make_camp(&mut self) -> Result<Vec<Event>, CommandError> {
        if self.camped {
            return Err(CommandError::AlreadyCamped);
        }
        // On the road the party has left the place, even while `party_at`
        // still names it. A town or temple city only refuses a camp pitched
        // inside it.
        if self.journey.is_none()
            && self
                .place(self.party_at)
                .is_some_and(|place| matches!(place.kind, PlaceKind::Town | PlaceKind::TempleCity))
        {
            return Err(CommandError::CannotCampInTown);
        }
        let on = self.date;
        let at = self.party_at;
        self.camped = true;
        let mut events = if let Some(journey) = self.journey {
            vec![Event::CampedOnRoad {
                from: journey.from,
                to: journey.to,
                on,
            }]
        } else {
            vec![Event::Camped { at, on }]
        };
        let moved = self.advance(hours_as_minutes(MAKE_CAMP_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        Ok(events)
    }

    /// Sleep in the pitched camp for [`REST_HOURS`]. This is the night:
    /// supplies are spent, consumed effects fire, and fatigue is restored as
    /// on a camped road. The camp stays pitched. The clock moves eight hours,
    /// and the date rolls only when those hours cross midnight.
    fn rest(&mut self) -> Result<Vec<Event>, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        let (spent_food, food_effects) = self.party_spends(ItemType::Food, 1);
        let (spent_water, water_effects) = self.party_spends(ItemType::Water, 1);
        let (spent_wood, wood_effects) = self.party_spends(ItemType::Wood, 1);
        let at = self.party_at;
        let on = self.date;
        self.restore_on_road();
        self.penalize_missing_supplies(spent_food, spent_water, spent_wood);
        let fatigue = self.member_fatigue();

        let mut events = vec![Event::Rested {
            at,
            on,
            fatigue,
            spent_food,
            spent_water,
            spent_wood,
        }];
        events.extend(food_effects);
        events.extend(water_effects);
        events.extend(wood_effects);
        let moved = self.advance(hours_as_minutes(REST_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        Ok(events)
    }

    fn pack_up(&mut self) -> Result<Vec<Event>, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        let on = self.date;
        let at = self.party_at;
        self.camped = false;
        let mut events = vec![Event::PackedUp { at, on }];
        let moved = self.advance(hours_as_minutes(PACK_UP_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        Ok(events)
    }

    /// Jump the clock forward. Refuses 0 and anything above 24 without
    /// changing the world. On the road, [`World::advance`] stops at a road
    /// encounter and the remaining hours are not spent.
    fn wait(&mut self, hours: u32) -> Result<Vec<Event>, CommandError> {
        if !(MIN_WAIT_HOURS..=MAX_WAIT_HOURS).contains(&hours) {
            return Err(CommandError::BadWait);
        }
        let moved = self.advance(hours_as_minutes(hours), AdvanceKind::Pass);
        let spent = moved.minutes / MINUTES_PER_HOUR;
        let mut events = moved.events;
        events.push(Event::Waited {
            hours: spent,
            on: self.date,
            hour: self.hour,
            minute: self.minute,
        });
        Ok(events)
    }

    /// Pass one hour. Turn-based time uses this when no other command spends it.
    fn step(&mut self) -> Result<Vec<Event>, CommandError> {
        let moved = self.advance(hours_as_minutes(STEP_HOURS), AdvanceKind::Spend);
        let mut events = moved.events;
        events.push(Event::Stepped {
            on: self.date,
            hour: self.hour,
            minute: self.minute,
        });
        Ok(events)
    }

    fn set_time_mode(&mut self, mode: TimeMode) -> Result<Vec<Event>, CommandError> {
        self.time_mode = mode;
        Ok(vec![Event::TimeModeChanged { mode }])
    }

    fn set_time_scale(&mut self, scale: u32) -> Result<Vec<Event>, CommandError> {
        if !(MIN_TIME_SCALE..=MAX_TIME_SCALE).contains(&scale) {
            return Err(CommandError::BadTimeScale);
        }
        if self.time_scale == scale {
            return Ok(Vec::new());
        }
        self.time_scale = scale;
        Ok(vec![Event::TimeScaleChanged { scale }])
    }

    /// How many of `item_type` the party carries.
    fn party_holding(&self, item_type: ItemType) -> u32 {
        self.people
            .iter()
            .filter(|person| person.in_party)
            .filter_map(|person| person.sheet.as_ref())
            .fold(0, |sum, sheet| sum.saturating_add(sheet.holding(item_type)))
    }

    /// Spends `count` of `item_type` from the party. False, and nothing is
    /// taken, when the party does not carry that many. A count of zero spends
    /// nothing and succeeds. Each item taken is consumed: its consumed
    /// effects fire on the person who carried it. Worn items are not spent.
    fn party_spends(&mut self, item_type: ItemType, count: u32) -> (bool, Vec<Event>) {
        if count == 0 {
            return (true, Vec::new());
        }
        if self.party_holding(item_type) < count {
            return (false, Vec::new());
        }
        let mut left = count;
        let mut events = Vec::new();
        for index in 0..self.people.len() {
            if !self.people[index].in_party || left == 0 {
                continue;
            }
            if self.people[index].sheet.is_none() {
                continue;
            }
            while left > 0 {
                let taken = {
                    let sheet = self.people[index]
                        .sheet
                        .as_mut()
                        .expect("the sheet was checked");
                    match sheet.take_one(item_type) {
                        Some(item) => item,
                        None => break,
                    }
                };
                left -= 1;
                events.extend(self.fire_consumed(index, &taken));
            }
        }
        (left == 0, events)
    }

    /// Fires the consumed effects of one item on the person at `index`. A
    /// reveal the world refuses reveals nothing: the item is already spent.
    fn fire_consumed(&mut self, index: usize, item: &Item) -> Vec<Event> {
        let payloads: Vec<EffectPayload> = item
            .effects
            .iter()
            .filter(|effect| effect.kind == EffectKind::Consumed)
            .map(|effect| effect.payload.clone())
            .collect();
        let mut events = Vec::new();
        if self.people[index].sheet.is_none() {
            return events;
        }
        for payload in payloads {
            let learned = self.fire(index, &item.name, &payload).unwrap_or_default();
            events.push(Event::EffectFired {
                person: PersonId(index as u32),
                item: item.name.clone(),
                kind: EffectKind::Consumed,
                payload,
            });
            events.extend(learned);
        }
        events
    }

    /// Fires one used or consumed payload of the item called `name` on the
    /// person at `index`. A reveal teaches the player; anything else changes
    /// the sheet.
    fn fire(
        &mut self,
        index: usize,
        name: &str,
        payload: &EffectPayload,
    ) -> Result<Vec<Event>, CommandError> {
        if let EffectPayload::Reveal(knowledge) = payload {
            let source = RevealSource::Item {
                item: name.to_string(),
            };
            return self.learn(knowledge, source);
        }
        if let Some(sheet) = self.people[index].sheet.as_mut() {
            sheet.apply_instant(payload.clone());
        }
        Ok(vec![])
    }

    fn player_index(&self) -> Result<usize, CommandError> {
        self.people
            .iter()
            .position(|person| person.is_player())
            .ok_or(CommandError::NoPlayer)
    }

    fn equip(&mut self, name: String, slot: EquipSlot) -> Result<Vec<Event>, CommandError> {
        let index = self.player_index()?;
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CommandError::NotCarrying(name));
        }
        let sheet = self.people[index]
            .sheet
            .as_ref()
            .ok_or(CommandError::NoPlayer)?;
        let Some(item) = sheet.inventory.iter().find(|item| item.name == name) else {
            return Err(CommandError::NotCarrying(name));
        };
        match item.slot {
            Some(fits) if fits == slot => {}
            _ => return Err(CommandError::DoesNotFit { item: name, slot }),
        }
        if sheet.equipped.iter().any(|worn| worn.slot == slot) {
            return Err(CommandError::SlotTaken(slot));
        }
        let sheet = self.people[index]
            .sheet
            .as_mut()
            .expect("the player sheet was checked");
        let item = sheet
            .take_named(&name)
            .expect("the pack was checked for this item");
        sheet.equipped.push(Equipped { slot, item });
        Ok(vec![Event::Equipped {
            person: PersonId(index as u32),
            item: name,
            slot,
        }])
    }

    fn unequip(&mut self, slot: EquipSlot) -> Result<Vec<Event>, CommandError> {
        let index = self.player_index()?;
        let sheet = self.people[index]
            .sheet
            .as_mut()
            .ok_or(CommandError::NoPlayer)?;
        let Some(pos) = sheet.equipped.iter().position(|worn| worn.slot == slot) else {
            return Err(CommandError::SlotEmpty(slot));
        };
        let worn = sheet.equipped.remove(pos);
        let name = worn.item.name.clone();
        sheet.carry(worn.item);
        Ok(vec![Event::Unequipped {
            person: PersonId(index as u32),
            item: name,
            slot,
        }])
    }

    fn use_item(&mut self, name: String) -> Result<Vec<Event>, CommandError> {
        let index = self.player_index()?;
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CommandError::NotCarrying(name));
        }
        let sheet = self.people[index]
            .sheet
            .as_ref()
            .ok_or(CommandError::NoPlayer)?;
        let Some(item) = sheet.inventory.iter().find(|item| item.name == name) else {
            return Err(CommandError::NotCarrying(name));
        };
        let payloads: Vec<EffectPayload> = item
            .effects
            .iter()
            .filter(|effect| effect.kind == EffectKind::Use)
            .map(|effect| effect.payload.clone())
            .collect();
        // Every reveal is checked first, so a refused one fires nothing.
        for payload in &payloads {
            if let EffectPayload::Reveal(knowledge) = payload {
                knowledge.check()?;
            }
        }
        let person = PersonId(index as u32);
        let mut events = vec![Event::Used {
            person,
            item: name.clone(),
        }];
        for payload in payloads {
            let learned = self.fire(index, &name, &payload)?;
            events.push(Event::EffectFired {
                person,
                item: name.clone(),
                kind: EffectKind::Use,
                payload,
            });
            events.extend(learned);
        }
        Ok(events)
    }

    /// Fatigue of each party member who has a sheet, as it stands now.
    fn member_fatigue(&self) -> Vec<MemberFatigue> {
        self.people
            .iter()
            .enumerate()
            .filter_map(|(index, person)| {
                if !person.in_party {
                    return None;
                }
                person.sheet.as_ref().map(|sheet| MemberFatigue {
                    person: PersonId(index as u32),
                    fatigue: sheet.fatigue,
                })
            })
            .collect()
    }

    /// Each missing supply hits every party member who has a sheet. A member
    /// without a sheet is skipped. The date and the sleepless streak stay put.
    fn penalize_missing_supplies(&mut self, spent_food: bool, spent_water: bool, spent_wood: bool) {
        if spent_food && spent_water && spent_wood {
            return;
        }
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            if !spent_food {
                sheet.fatigue = sheet.fatigue.saturating_sub(MISSING_FOOD_FATIGUE);
            }
            if !spent_water {
                sheet.health = sheet.health.saturating_sub(MISSING_WATER_HEALTH);
            }
            if !spent_wood {
                sheet.resilience = sheet.resilience.saturating_sub(MISSING_WOOD_RESILIENCE);
            }
        }
    }

    fn write_journal(&mut self, text: String) -> Result<Vec<Event>, CommandError> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(CommandError::EmptyJournalEntry);
        }
        self.journal.push(JournalEntry {
            date: self.date,
            at: self.party_at,
            text,
        });
        Ok(vec![Event::JournalWritten {
            at: self.party_at,
            on: self.date,
        }])
    }

    fn add_place(&mut self, name: String, length: Distance) -> Result<Vec<Event>, CommandError> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let key = key_for(&name);
        if key.is_empty() {
            return Err(CommandError::EmptyPlaceName);
        }
        if length.is_zero() {
            return Err(CommandError::NoDistance);
        }
        if let Some(existing) = self.find_place(&name).or_else(|| self.find_place(&key)) {
            return Err(CommandError::PlaceExists(
                self.place_name(existing).to_string(),
            ));
        }

        let from = self.party_at;
        let region = self.place(from).and_then(|p| p.region.clone());
        let place = PlaceId(self.places.len() as u32);
        self.places.push(Place {
            key,
            name,
            kind: PlaceKind::Landmark,
            region,
            county: None,
            temple: None,
            sites: Vec::new(),
            unconnected: false,
            elevation: None,
            notes: String::new(),
            grid: None,
        });
        self.roads.push(Road {
            a: from,
            b: place,
            length,
            encounter_chance: NEW_ROAD_ENCOUNTER_CHANCE,
        });
        Ok(vec![Event::PlaceAdded {
            place,
            from,
            length,
            on: self.date,
        }])
    }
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
