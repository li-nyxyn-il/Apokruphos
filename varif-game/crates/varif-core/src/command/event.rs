//! What happened: the events a command reports.

use super::*;
use crate::favor::Beyond;
use crate::mythos::Tone;
use crate::provisions::Night;
use crate::trade::ShutWhy;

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
    /// DEBUG: the dev menu changed the world ([`crate::DebugCommand`]).
    DebugApplied {
        what: String,
    },
    /// The player chose who they are, and the Pylgrymage begins.
    PlayerConfigured {
        person: PersonId,
        name: String,
        on: Date,
    },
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
    /// The party lay down where it stood, with no camp.
    HaltedRough {
        at: PlaceId,
        on: Date,
        /// As for [`Event::Rested`].
        on_road: bool,
    },
    /// The party slept in its pitched camp and the night passed.
    Rested {
        at: PlaceId,
        on: Date,
        /// True when the camp is beside a road, between places; `at` is
        /// then the place the party last left.
        on_road: bool,
        /// Fatigue of each party member who has a sheet, after the night.
        fatigue: Vec<MemberFatigue>,
        /// What the night took from the stores. What ran short cost them
        /// ([`crate::provisions`]).
        night: Night,
        /// True when the night was a rough halt, with no fire.
        rough: bool,
    },
    /// Those of the company the inn had no bed for camped outside the town.
    SleptOutside {
        people: u32,
        night: Night,
    },
    /// The pitched camp was taken down.
    PackedUp {
        at: PlaceId,
        on: Date,
        /// True when the camp was beside a road, as for [`Event::Rested`].
        on_road: bool,
    },
    /// The party slept eight hours at an inn or a residence.
    Slept {
        at: PlaceId,
        site: SiteId,
        on: Date,
        /// Fatigue of each party member who has a sheet, after the night.
        fatigue: Vec<MemberFatigue>,
        /// What was paid, in copper. Zero at a residence. An inn pays [`INN_COPPER`].
        copper: u32,
    },
    /// Party members did something for the first time ([`crate::deeds`]).
    /// Only those it was new to are listed.
    DeedDone {
        people: Vec<PersonId>,
        deed: Deed,
        /// How many deeds it counts as.
        worth: u32,
    },
    /// People begin to tell of something the player did
    /// ([`crate::mythos`]).
    TaleStarted {
        text: String,
        at: PlaceId,
        tone: Tone,
        size: u32,
    },
    /// The player did something that a companion may care about, and that no
    /// other event tells of ([`crate::cares`]).
    ActShown {
        done: crate::cares::Done,
    },
    /// It moved what a companion thinks of the player by this much. `seen` is
    /// false when they only heard of it.
    ActMinded {
        person: PersonId,
        act: crate::cares::Act,
        by: i32,
        seen: bool,
    },
    /// The player is about to do something grave, by its key, and is warned.
    /// Nothing has been done yet: choosing it again does it
    /// ([`crate::favor`]).
    GraveActWarned {
        act: String,
    },
    /// The player did something that offends a Beyond.
    GraveActDone {
        act: String,
    },
    /// The player understood a Divine Insight, by its key.
    InsightGained {
        insight: String,
    },
    /// The player's standing with a Beyond changed.
    FavorChanged {
        beyond: Beyond,
        standing: i32,
    },
    /// The player found the Apokruphal teaching of a Beyond
    /// ([`crate::apokrupha`]).
    TeachingFound {
        beyond: Beyond,
    },
    /// The player adheres to it now.
    TeachingTakenUp {
        beyond: Beyond,
    },
    /// The player adheres to it no longer.
    TeachingRenounced {
        beyond: Beyond,
    },
    /// The player performed a profane rite, by its key.
    ProfaneRitePerformed {
        rite: String,
    },
    /// Someone saw it. `by` people were near.
    ProfaneRiteSeen {
        by: u32,
    },
    /// The player did penance for one grave act. `left` are still owed.
    PenanceDone {
        beyond: Beyond,
        left: u32,
    },
    /// A night's rest gave the player some health back, by the Phionyx's
    /// gift.
    HealthRestored {
        person: PersonId,
        health: u32,
    },
    /// The player had a lesson in a tongue, from a companion or, with no
    /// `teacher`, at a nedia ([`crate::tongues`]).
    Studied {
        person: PersonId,
        tongue: Tongue,
        teacher: Option<PersonId>,
        hours: u32,
    },
    /// The player found a text, by its key ([`crate::library`]).
    TextFound {
        text: String,
    },
    /// The player studied a text as a Scholar, and its scholarly pass is
    /// open.
    TextStudied {
        text: String,
    },
    /// The player did the task that level 7 of a tongue asks for.
    ScholarTaskDone {
        tongue: Tongue,
    },
    /// Someone holds a tongue at level 7 now.
    BecameScholar {
        person: PersonId,
        tongue: Tongue,
    },
    /// Someone learned some of a tongue, by study or by talking.
    TongueLearned {
        person: PersonId,
        tongue: Tongue,
        /// The hundredths of it they now have.
        learned: u32,
        /// The level this brought them to, when it is a new one.
        risen_to: Option<u32>,
    },
    /// Someone in the party took a rank of a skill ([`crate::skills`]).
    SkillRaised {
        person: PersonId,
        skill: Skill,
        rank: u32,
    },
    /// After a night's sleep, a party member's deeds raised their level.
    LevelTaken {
        person: PersonId,
        level: u32,
    },
    /// The night restored resilience to these party members (rites and
    /// wards, P1). Only those who gained are listed, with what they have now;
    /// the event is left out when nobody did.
    ResilienceRestored {
        resilience: Vec<MemberResilience>,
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
    /// A point was marked on the player's map, or a mark was moved.
    PlaceMarked {
        key: String,
        name: String,
        source: RevealSource,
    },
    /// A mark was taken off the player's map.
    MarkRemoved {
        key: String,
        name: String,
    },
    /// The party crossed open country in a straight line, on the way to a
    /// road or a point of the map ([`crate::across`], [`crate::way`]).
    CrossedCountry {
        from: crate::space::WorldCell,
        to: crate::space::WorldCell,
        time: GameMinutes,
        /// When it came to `to`.
        on: Date,
        hour: u32,
        minute: u32,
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
    /// One of the party put an item from the packs into a slot.
    Equipped {
        person: PersonId,
        item: String,
        slot: EquipSlot,
    },
    /// One of the party took an item out of a slot and put it back in the pack.
    Unequipped {
        person: PersonId,
        item: String,
        slot: EquipSlot,
    },
    /// The party left something behind ([`Command::Drop`]).
    Dropped {
        item: String,
        count: u32,
        /// It lies in a wagon of the party's that stands here.
        in_wagon: bool,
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
    /// The party paid an NPC, in any mix of coins.
    CoinsPaid {
        person: PersonId,
        copper: u32,
    },
    /// Items were made from nothing and given to the player.
    ItemGranted {
        item: String,
        count: u32,
    },
    /// An NPC taught the player the litany.
    LitanyTaught {
        person: PersonId,
    },
    /// A merchant showed the player what they have: a front end opens the
    /// trade screen ([`crate::World::trade_view`]).
    WaresShown {
        person: PersonId,
    },
    /// The party bought an animal, which is `owner`'s and has this name.
    AnimalBought {
        name: String,
        mob: MobId,
        owner: PersonId,
    },
    /// The party let one of its animals go for good.
    TurnedLoose {
        name: String,
        mob: MobId,
    },
    /// The party's goods went up or down a cliff by pulley.
    PulleyPaid {
        copper: u32,
    },
    /// The party left its wagon standing where it is.
    WagonLeft {
        on_the_road: bool,
    },
    /// A wagon left on the road is no longer there.
    WagonLost,
    /// The party took places in a caravan to `to`, for `paid` copper or as
    /// its guards.
    CaravanJoined {
        to: PlaceId,
        paid: u32,
        guard: bool,
    },
    /// The party's ride with the caravan to `to` is over.
    CaravanLeft {
        to: PlaceId,
        why: crate::caravan::RideOver,
    },
    /// The guards of the caravan the party pays to ride with drove off what
    /// attacked it. Follows [`Event::MobsMet`] in place of a fight.
    CaravanDefended {
        mob: MobId,
        count: u8,
    },
    /// A merchant was asked to trade, and is not trading now.
    StallShut {
        person: PersonId,
        why: ShutWhy,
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
    /// The party closed a deal with a merchant ([`Command::Trade`]). Goods
    /// are by key ([`crate::trade::Good`]). At most one of `paid` and
    /// `earned` is not zero: the difference that changed hands, in copper.
    Traded {
        person: PersonId,
        bought: Vec<(String, u32)>,
        sold: Vec<(String, u32)>,
        paid: u32,
        earned: u32,
    },
    /// A fallen fighter's coins and trade goods were taken (the Rob fate),
    /// and any horse beyond their first. `copper` is what the coins were all
    /// worth together.
    Robbed {
        person: PersonId,
        by: Option<PersonId>,
        copper: u32,
        /// What goods were taken, and how many of each.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        goods: Vec<(String, u32)>,
        /// The names of the horses led off.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        horses: Vec<String>,
    },
    /// A fallen fighter was taken captive (the Capture fate). When it is the
    /// player, [`Event::Held`] follows. Someone the player takes walks with
    /// the party ([`crate::captives`]).
    Captured {
        person: PersonId,
        by: Option<PersonId>,
    },
    /// The party is held ([`crate::captivity`]): the player and the
    /// companions in `with`. Those in `away` are free.
    Held {
        by: Option<PersonId>,
        kind: crate::captivity::CaptorKind,
        with: Vec<PersonId>,
        away: Vec<PersonId>,
    },
    /// Word went out for a ransom. The answer takes `time`, there and back.
    RansomSent {
        to: crate::captivity::Lender,
        copper: u32,
        time: GameMinutes,
    },
    /// A captive tried to get away and was hurt for it.
    EscapeFailed {
        person: PersonId,
    },
    /// The party is no longer held.
    Freed {
        how: crate::captivity::Freedom,
    },
    /// The guards at a gate have stopped the party ([`crate::law`]).
    StoppedByGuards {
        by: PersonId,
        at: PlaceId,
    },
    /// Robbers have stopped the party on the road ([`crate::robbers`]), and
    /// ask for `toll` copper.
    StoppedByRobbers {
        by: PersonId,
        count: u32,
        toll: u32,
    },
    /// The party paid robbers to let it by.
    RobbersPaid {
        by: PersonId,
        copper: u32,
    },
    /// The player sold a captive to a slaver for this much copper.
    Sold {
        person: PersonId,
        to: PersonId,
        copper: u32,
    },
    /// The player bought them back, and they went home free.
    BoughtBack {
        person: PersonId,
        from: PersonId,
        copper: u32,
    },
    /// A companion went on alone, out of the party's sight for good.
    WentOnAlone {
        person: PersonId,
    },
    /// The evening went on something a quest offered, told in its words.
    DoneAtNight {
        says: String,
    },
    /// Someone who loses each day as they sleep woke without yesterday.
    Forgot {
        person: PersonId,
    },
    /// A companion left in the night ([`crate::staying`]). Without a
    /// `cause`, it was over someone the player sold.
    WalkedOut {
        person: PersonId,
        #[serde(default)]
        cause: Option<crate::staying::Cause>,
    },
    /// A companion wants to leave, or with `back` one who left would come
    /// back, and waits for the player's answer.
    AsksToSpeak {
        person: PersonId,
        cause: crate::staying::Cause,
        back: bool,
    },
    CompanionAnswered {
        person: PersonId,
        answer: crate::staying::Answer,
    },
    /// Payday: these many of the company were paid this much copper.
    WagesPaid {
        people: u32,
        copper: u32,
    },
    /// Payday, and the party did not have the wages of these many.
    WagesMissed {
        people: u32,
        copper: u32,
    },
    /// The player went on without the camp, and these many stayed in it.
    CampLeft {
        people: u32,
        minder: Option<PersonId>,
    },
    /// The player is back with the camp, or with a company that was
    /// `pitched` no longer.
    CampJoined {
        people: u32,
        pitched: bool,
    },
    CampSentFor {
        to: PlaceId,
        time: GameMinutes,
    },
    /// The company the player sent for is there.
    CampArrived {
        at: PlaceId,
    },
    PutInCharge {
        person: PersonId,
    },
    /// These many joined the company under a companion
    /// ([`crate::bands`]).
    Hired {
        captain: PersonId,
        hands: u32,
        fighters: u32,
    },
    BandLetGo {
        captain: PersonId,
        people: u32,
    },
    /// They answer to `to` from now on.
    BandHandedOver {
        to: PersonId,
        people: u32,
    },
    /// Hired people had enough, or have gone.
    BandLeaves(crate::bands::BandNews),
    /// Told on the player's return: someone in the camp has had enough, and
    /// was talked round.
    WarnedAtCamp {
        person: PersonId,
        cause: crate::staying::Cause,
    },
    /// A quest that closed without someone goes on, now that they are back.
    QuestReopened {
        quest: String,
        known: bool,
    },
    /// Someone is no longer the party's captive ([`crate::captives`]).
    CaptiveGone {
        person: PersonId,
        how: crate::captives::CaptiveEnd,
    },
    /// Something happened to one of the dead ([`crate::burial`]).
    Dead {
        person: PersonId,
        deed: crate::burial::DeadDeed,
    },
    /// The player paid for their crimes: the law, or the kin of the dead.
    BloodPricePaid {
        copper: u32,
    },
    /// A fallen fighter was left to get up (the Leave fate).
    Spared {
        person: PersonId,
        by: Option<PersonId>,
    },
    /// A wound that no fight gave, such as an oath's cut.
    WoundTaken {
        person: PersonId,
        severity: Severity,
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
    /// The party gathered this from a plant or whatever else burns.
    Gathered {
        supply: crate::gather::Supply,
        what: String,
        count: u32,
    },
    /// The party stood at a leaguestone and read it, or tried to
    /// ([`crate::leaguestones`]).
    LeaguestoneRead {
        stone: String,
        readings: Vec<crate::leaguestones::Reading>,
    },
    /// The party filled this many flasks, from the rain or at a source of
    /// water.
    FlasksFilled {
        count: u32,
        rain: bool,
    },
    /// The party cut this many rations from a carcass, and left the rest.
    Harvested {
        carcass: u32,
        mob: MobId,
        count: u32,
        left: u32,
    },
    /// A wild animal ate from the player's hand, and will follow after `left`
    /// more such meals.
    AteFromHand {
        mob: MobId,
        left: u32,
    },
    /// A wild animal is the party's now, under this name.
    Tamed {
        mob: MobId,
        name: String,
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
    /// Who keeps the night watch in camp changed. `None`: nobody.
    WatchSet {
        watcher: Option<PersonId>,
    },
    /// Someone took up a camp's work, or laid theirs down.
    JobSet {
        person: PersonId,
        job: Option<crate::evening::Job>,
    },
    /// `by` cooked for everyone.
    Cooked {
        by: PersonId,
    },
    /// `by` tended the wounds of `person` through the night.
    Tended {
        by: PersonId,
        person: PersonId,
    },
    /// What the scout says in the morning: the sky soon and later, and the
    /// day's road if the party is on one.
    Scouted {
        by: PersonId,
        skies: [crate::weather::SkyState; 2],
        road: Option<crate::evening::RoadAhead>,
    },
    /// Who of the company goes with the player changed. `going` is all of
    /// them now, without the player.
    GoingChosen {
        going: Vec<PersonId>,
    },
    /// Some of the company went out to do `task` near the party.
    SentOut {
        people: Vec<PersonId>,
        task: crate::errands::Task,
    },
    /// The party waited `minutes` for `people`, who are on an errand. Less
    /// than they needed when something came up.
    WaitedFor {
        people: Vec<PersonId>,
        minutes: u32,
    },
    /// They are back, with what they brought and what they saw.
    CameBack {
        people: Vec<PersonId>,
        task: crate::errands::Task,
        brought: Vec<(crate::gather::Supply, u32)>,
        seen: Vec<crate::errands::Finding>,
    },
    /// The party came to a leaguestone by the road, or passed one, which is
    /// now `back` behind it.
    LeaguestoneReached {
        back: Distance,
    },
    /// The camp just made is at a leaguestone, which keeps wraiths away.
    CampedAtLeaguestone,
    /// A haunting spirit attacked a camp with a watch or a leaguestone, so
    /// the party starts the fight warded.
    CampWarded,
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
    /// Someone in camp spoke a rite over a spirit that haunts the player.
    /// [`Event::HauntEnded`] follows a correct one, and a fight a wrong one.
    RiteSpoken {
        speaker: PersonId,
        spirit: u32,
        mob: MobId,
        correct: bool,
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
        /// The horse's.
        name: String,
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
            Event::ActShown { .. }
            | Event::QuestSignal { .. }
            | Event::TopicAdded { .. }
            | Event::TopicRemoved { .. } => true,
            _ => false,
        }
    }
}

/// One party member's fatigue after a night that changed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberFatigue {
    pub person: PersonId,
    pub fatigue: u32,
}

/// One party member's resilience after a night that restored some.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberResilience {
    pub person: PersonId,
    pub resilience: u32,
}
