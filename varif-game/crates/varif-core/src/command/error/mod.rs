//! Why a command was refused.

use super::*;
use crate::character::SheetError;
use crate::favor::Beyond;
use crate::text::coins_text;
use crate::trade::{trade_book, ShutWhy};

mod describe;
use describe::*;

/// What the player is told on trying to kill someone essential. Casimir's
/// words by approval (Death and Capture, 22 Dec 2026).
pub const NOT_BY_YOU: &str = "Not here, and not by you.";

/// Why a command was refused. A refused command changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// DEBUG: the dev menu asked for something that cannot be done, and why.
    DebugRefused(String),
    UnknownPlace(PlaceId),
    AlreadyThere,
    NoRoad {
        from: PlaceId,
        to: PlaceId,
    },
    EmptyJournalEntry,
    /// The player's character needs a name.
    EmptyPlayerName,
    /// The player's character cannot be as chosen, and why.
    BadSheet(SheetError),
    /// Who the player is can only be chosen before the journey starts.
    JourneyStarted,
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
    /// Only someone in the party can do this.
    NotInParty(PersonId),
    /// The person is not following the party, so cannot be dismissed.
    NotFollowing,
    /// More than [`crate::company::GO_WITH`] were asked to go with the player.
    TooManyToGo,
    /// Who goes with the player can only be chosen where the whole company
    /// is.
    CompanyApart,
    /// A crossing to reveal has a blank key.
    BlankCrossing,
    /// A mark on the map with no key or no name.
    BlankMark,
    /// No mark on the player's map has this key.
    UnknownMark(String),
    /// An area to reveal is wider or taller than [`MAX_AREA_SIDE`] cells.
    AreaTooLarge,
    /// No crossing has this key.
    UnknownCrossing(String),
    /// A crossing on the road is closed to the party's travel mode.
    CrossingClosed(String),
    /// The party carries more than it can set off with
    /// ([`crate::World::party_load`]).
    Overloaded {
        load: u32,
        limit: u32,
    },
    /// Supplies are gathered in the wild, not in a town.
    NotInTheWild,
    /// Nothing there gives that now.
    NothingToGather,
    /// No leaguestone with anything carved on it has that key.
    NothingToRead,
    /// The party carries all it can.
    NoRoomInPacks,
    /// Nobody tames this species, or this one is tame already.
    NeverTame(MobId),
    /// The player is not good enough with animals for this species: it takes
    /// this rank of [`crate::Skill::AnimalHandling`].
    ShiesFromYou {
        mob: MobId,
        rank: u32,
    },
    /// The party has no food to hold out to it.
    NothingToFeed(MobId),
    /// They are out on an errand already.
    OnAnErrand(PersonId),
    /// They do not fight, so they do not hunt.
    DoesNotHunt(PersonId),
    /// Nobody was named to be sent out.
    NobodySent,
    /// [`crate::Command::WaitForErrand`]: there is nobody to wait for.
    NobodyOut,
    /// They are on no errand that waits for a plan.
    NoErrand(PersonId),
    /// Every flask is full ([`crate::World::empty_flasks`]).
    FlasksFull,
    /// It is not raining on the party.
    NoRain,
    /// The carcass is gone.
    NoCarcass,
    /// There is nothing to eat on the carcass, or nothing left.
    NoMeat,
    /// The item has a part in a story and cannot be left behind.
    PartOfAStory(String),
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
    /// The player cannot take the next rank of a skill.
    SkillLocked(SkillLock),
    /// Nobody here can teach the tongue: no fluent companion in camp, and no
    /// nedia that has it.
    NobodyTeaches(Tongue),
    /// No act in `data/beyonds.ron` has this key.
    UnknownGraveAct(String),
    /// No Insight in `data/beyonds.ron` has this key.
    UnknownInsight(String),
    /// The party is not at the krypt of a Beyond that has forsaken the
    /// player.
    NoPenanceHere,
    /// The player has not found the Apokruphal teaching of this Beyond.
    NoTeaching(Beyond),
    /// The player adheres to it already.
    AlreadyAdheres(Beyond),
    /// The party is not at the krypt of a Beyond whose teaching the player
    /// adheres to.
    NothingToRenounce,
    /// The player can perform no profane rite of this Beyond here and now.
    NoProfaneRite(Beyond),
    /// No text in `data/texts.ron` has this key.
    UnknownText(String),
    /// The player is no Scholar of its tongue, does not hold it, is on the
    /// move, or has all there is in it.
    CannotStudyText,
    /// The player lacks what level 7 of this tongue asks for.
    NotYetScholar(Tongue),
    /// The player speaks it fluently already, and no study goes further.
    NothingToLearn(Tongue),
    /// The player has had a lesson today.
    AlreadyStudied,
    TooTiredToStudy,
    /// The party must pack up first: before it travels, or sleeps at an inn.
    StillCamped,
    /// The party is inside a town or temple city, and cannot pitch camp there.
    CannotCampInTown,
    /// The camp has no place for somebody, or for a wagon or an animal.
    CampTooSmall,
    /// An inn night, or what an NPC asks, costs more than the party's coins are worth.
    CannotAfford,
    /// The person is not one who trades.
    NotAMerchant(PersonId),
    /// The merchant is too hostile to deal with the party.
    WillNotTrade(PersonId),
    /// The merchant is not trading now, and why.
    StallShut {
        person: PersonId,
        why: ShutWhy,
    },
    /// A deal with nothing bought and nothing sold.
    EmptyDeal,
    /// No good has this key.
    UnknownGood(String),
    /// The merchant neither buys nor sells this good.
    NotDealtIn {
        person: PersonId,
        good: String,
    },
    /// The stall holds fewer of the good than the deal asks for.
    NotEnoughStock {
        good: String,
        left: u32,
    },
    /// One of the good is not worth a copper to the merchant.
    NotWorthACopper(String),
    /// The deal costs more than the party's coins are worth.
    PriceTooHigh {
        copper: u32,
    },
    /// The merchant would owe more than is in their purse.
    MerchantCannotPay {
        person: PersonId,
        copper: u32,
    },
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
    /// The Pylgrym is dead, which ends the telling: nothing more can be done
    /// in this world ([`crate::ending`]).
    PylgrymDead,
    /// The party is held captive ([`crate::captivity`]), so this cannot be
    /// done.
    Held,
    /// Nobody holds the party.
    NotHeld,
    /// The day's one choice as a captive is made.
    ChosenToday,
    /// Word has already gone out for a ransom.
    RansomSent,
    /// They would not pay a ransom, or not in time.
    NoRansom,
    /// No captor is there to talk to.
    NobodyToTalkTo,
    /// Nothing is owed to them.
    NothingOwed,
    /// The guards at a gate, or robbers on the road, wait for an answer
    /// ([`crate::law`], [`crate::robbers`]).
    Stopped,
    /// Nobody has stopped the party.
    NotStopped,
    /// Nobody waits for that answer.
    NobodyAsks,
    /// Nobody of that name would stay in the camp.
    NotStaying(PersonId),
    /// A rough halt is no camp, and nothing can be left standing.
    NoCampToLeave,
    /// The party has left one camp standing already.
    CampStandsElsewhere,
    /// The party has no camp standing.
    NoCampStands,
    /// The standing camp is more than [`crate::CAMP_REACH`] away.
    CampNotNear,
    /// The standing camp is too near to pitch another, or to send word to.
    CampIsNear,
    /// The company has been sent for already.
    CampOnItsWay,
    NobodyInCamp,
    /// Word goes out from a place, not from the road.
    NobodyToSend,
    /// Every companion watches a captive already, or there is none.
    NobodyToGuard,
    /// No slaver here would take them.
    NotForSale,
    /// They were not sold here, or too long ago to be had back.
    OutOfReach,
    /// Nobody dead by that name is here to tend.
    NoBodyHere,
    /// A body takes a wagon or a spare horse.
    NothingToCarryThem,
    /// None of their own people are here to take them.
    NobodyToTakeThem,
    NoRockHere,
    NoKraiarkHere,
    /// They carried nothing.
    NothingToTake,
    /// Only adults are taken captive.
    TooYoungToHold,
    /// The party does not hold them.
    NotACaptive,
    /// The law here has nothing against the player.
    NotWanted,
    /// No price answers for one of the crimes.
    NeedsPardon,
    /// A fight is on, and only [`Command::SubmitPlans`],
    /// [`Command::AutoResolve`], [`Command::ChooseFate`] and
    /// [`Command::PayBloodPrice`] are accepted.
    InFight,
    /// Only what is in the hands can be changed in the middle of a fight.
    NotInAFight,
    /// There is no other weapon to take in hand.
    NoOtherWeapon,
    /// Nobody in the fight would take a blood price, or not any more.
    NoBloodPrice,
    /// There is no fight to play a round of.
    NoFight,
    /// Those the player would let go still fight, or are not this many cells
    /// off yet.
    StillNear(u32),
    /// A plan was given for a fighter not on the party's side.
    NotYourFighter(ActorKey),
    /// No fate is waiting to be chosen for this fighter.
    NoFateDue(ActorKey),
    /// An animal can only be killed or left (C5).
    FateNotForAnimals(Fate),
    /// Only a spirit gives [`Fate::Haunt`]; the player never chooses it
    /// (C8).
    HauntIsNotAChoice,
    /// The evening has gone on something else.
    EveningSpent,
    /// A rough halt has no evening.
    NoEvening,
    /// Nobody has a talk that could be told tonight ([`crate::talks`]).
    NothingNew,
    /// Nobody goes off alone from here ([`crate::World::can_part`]).
    CannotPart,
    /// Nobody here is looking for work ([`crate::World::for_hire`]).
    NobodyToHire,
    /// Nobody was hired under this person ([`crate::bands`]).
    NoBand,
    /// One captain can't have people both here and in the standing camp.
    BandElsewhere,
    /// A night watch needs wood for a fire.
    WatchNeedsFire,
    /// A rite was already spoken over this spirit tonight.
    RiteTriedTonight,
    /// The spirit does not answer this speaker.
    RiteUnheard(RiteUnmoved),
    /// The player has no haunt to lift.
    NotHaunted,
    /// The NPC is no Kraiark, so they can't lift a haunt.
    NotAKraiark(PersonId),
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
    /// Nobody may kill the person ([`crate::World::essential`]).
    Essential(PersonId),
    /// The person is dead.
    Dead(PersonId),
    /// An action about the NPC being talked to ran with no NPC (in a quest).
    NoSpeaker,
    /// The NPC cannot teach a litany they do not know.
    DoesNotKnowLitany(PersonId),
    /// No person has this key.
    UnknownPersonKey(String),
    /// An action names a place that is not in the world.
    UnknownPlaceKey(String),
    /// The person has no topic with this id.
    UnknownTopic(String),
    /// A caravan does not go a cell at a time, and some orders are for a party
    /// on foot only.
    NotOnFoot,
    /// The party does not own what this way of travelling takes.
    CannotTravel(crate::stable::Missing),
    /// Horses, oxen and wagons can't go up or down a cliff.
    CliffStopsAnimals,
    /// The pulleys up and down the cliff take this for the party's goods,
    /// and it does not have it.
    PulleyCosts {
        copper: u32,
    },
    /// The party rides with a caravan, which goes its own way and keeps to
    /// the road.
    InCaravan,
    /// The party has no places in a caravan to give up.
    NotInCaravan,
    /// No caravan leaves here today for the place with this key.
    NoCaravan(String),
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

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            error @ (CommandError::DebugRefused { .. }
            | CommandError::UnknownPlace { .. }
            | CommandError::AlreadyThere
            | CommandError::NoRoad { .. }
            | CommandError::EmptyJournalEntry
            | CommandError::EmptyPlayerName
            | CommandError::BadSheet { .. }
            | CommandError::JourneyStarted
            | CommandError::EmptyPlaceName
            | CommandError::PlaceExists { .. }
            | CommandError::OnTheRoad
            | CommandError::NoHours
            | CommandError::NowhereToWalk
            | CommandError::NoTownGrid
            | CommandError::OffGrid
            | CommandError::NotWalkable
            | CommandError::Unreachable
            | CommandError::UnknownSite { .. }
            | CommandError::UnknownPerson { .. }
            | CommandError::UnknownFaction { .. }
            | CommandError::UnknownRole { .. }
            | CommandError::RoleTaken { .. }
            | CommandError::DoesNotHoldRole { .. }
            | CommandError::UnknownCrimeKind { .. }
            | CommandError::UnknownCrime { .. }
            | CommandError::CrimeNotOpen { .. }
            | CommandError::NotAMember { .. }
            | CommandError::NotInParty { .. }
            | CommandError::AlreadyInParty
            | CommandError::TooManyToGo
            | CommandError::CompanyApart
            | CommandError::NotFollowing
            | CommandError::BlankCrossing
            | CommandError::BlankMark
            | CommandError::UnknownMark { .. }
            | CommandError::UnknownCrossing { .. }
            | CommandError::CrossingClosed { .. }
            | CommandError::Overloaded { .. }
            | CommandError::NotInTheWild
            | CommandError::NothingToGather
            | CommandError::NothingToRead
            | CommandError::NoRoomInPacks
            | CommandError::NeverTame(_)
            | CommandError::ShiesFromYou { .. }
            | CommandError::NothingToFeed(_)
            | CommandError::OnAnErrand(_)
            | CommandError::DoesNotHunt(_)
            | CommandError::NobodySent
            | CommandError::NobodyOut
            | CommandError::NoErrand(_)
            | CommandError::FlasksFull
            | CommandError::NoRain
            | CommandError::NoCarcass
            | CommandError::NoMeat
            | CommandError::PartOfAStory { .. }
            | CommandError::AreaTooLarge
            | CommandError::NotHere) => describe_world_and_travel(error, f),
            error @ (CommandError::PylgrymDead
            | CommandError::InFight
            | CommandError::NotInAFight
            | CommandError::NoOtherWeapon
            | CommandError::NoFight
            | CommandError::StillNear(_)
            | CommandError::NotYourFighter { .. }
            | CommandError::NoFateDue { .. }
            | CommandError::FateNotForAnimals { .. }
            | CommandError::HauntIsNotAChoice
            | CommandError::EveningSpent
            | CommandError::NoEvening
            | CommandError::CannotPart
            | CommandError::NobodyToHire
            | CommandError::NoBand
            | CommandError::BandElsewhere
            | CommandError::NothingNew
            | CommandError::WatchNeedsFire
            | CommandError::RiteTriedTonight
            | CommandError::RiteUnheard { .. }
            | CommandError::NotHaunted
            | CommandError::NotAKraiark { .. }
            | CommandError::UnknownHaunt { .. }
            | CommandError::UnknownMob { .. }
            | CommandError::NotHuntable { .. }
            | CommandError::NeverAFoe { .. }
            | CommandError::BadPlan { .. }
            | CommandError::NotRecruitable
            | CommandError::NoDistance
            | CommandError::IndexOutOfRange
            | CommandError::HostilityTowardItself
            | CommandError::NoAttitude
            | CommandError::TooTired
            | CommandError::EmptySpan
            | CommandError::NoRoadForLeg { .. }
            | CommandError::LegNotToPlace
            | CommandError::SiteOnTheRoad
            | CommandError::NotAtAnInn
            | CommandError::AlreadyCamped
            | CommandError::NotCamped) => describe_fights_and_camp(error, f),
            error @ (CommandError::UnknownGraveAct { .. }
            | CommandError::UnknownInsight { .. }
            | CommandError::NoTeaching { .. }
            | CommandError::AlreadyAdheres { .. }
            | CommandError::NothingToRenounce
            | CommandError::NoProfaneRite { .. }
            | CommandError::UnknownText { .. }
            | CommandError::CannotStudyText
            | CommandError::NotYetScholar { .. }
            | CommandError::NoPenanceHere
            | CommandError::SkillLocked { .. }
            | CommandError::NobodyTeaches { .. }
            | CommandError::NothingToLearn { .. }
            | CommandError::AlreadyStudied
            | CommandError::TooTiredToStudy
            | CommandError::StillCamped
            | CommandError::CampTooSmall
            | CommandError::CannotCampInTown
            | CommandError::CannotAfford
            | CommandError::NotAMerchant { .. }
            | CommandError::WillNotTrade { .. }
            | CommandError::StallShut { .. }
            | CommandError::EmptyDeal
            | CommandError::UnknownGood { .. }
            | CommandError::NotDealtIn { .. }
            | CommandError::NotEnoughStock { .. }
            | CommandError::NotWorthACopper { .. }
            | CommandError::PriceTooHigh { .. }
            | CommandError::MerchantCannotPay { .. }) => describe_faith_study_trade(error, f),
            error @ (CommandError::NoPlayer
            | CommandError::NotCarrying { .. }
            | CommandError::DoesNotFit { .. }
            | CommandError::SlotTaken { .. }
            | CommandError::SlotEmpty { .. }
            | CommandError::NotAnNpc
            | CommandError::InConversation
            | CommandError::NotInConversation
            | CommandError::UnknownLine { .. }
            | CommandError::NothingToSay
            | CommandError::MissingNode { .. }
            | CommandError::UnknownQuest { .. }
            | CommandError::QuestStarted { .. }
            | CommandError::QuestNotStarted { .. }
            | CommandError::UnknownStage { .. }
            | CommandError::CannotAbandon { .. }
            | CommandError::NotJoinable { .. }
            | CommandError::AlreadyMember { .. }
            | CommandError::NotInFaction { .. }
            | CommandError::BadFactionKey { .. }
            | CommandError::Essential { .. }
            | CommandError::Held
            | CommandError::NotHeld
            | CommandError::ChosenToday
            | CommandError::RansomSent
            | CommandError::NoRansom
            | CommandError::NobodyToTalkTo
            | CommandError::NothingOwed) => describe_items_talk_quests(error, f),
            error @ (CommandError::Stopped
            | CommandError::NotForSale
            | CommandError::OutOfReach
            | CommandError::NobodyToGuard
            | CommandError::NoBodyHere
            | CommandError::NothingToCarryThem
            | CommandError::NobodyToTakeThem
            | CommandError::NoRockHere
            | CommandError::NoKraiarkHere
            | CommandError::NothingToTake
            | CommandError::TooYoungToHold
            | CommandError::NotACaptive
            | CommandError::NobodyAsks
            | CommandError::NotStaying { .. }
            | CommandError::NoCampToLeave
            | CommandError::CampStandsElsewhere
            | CommandError::NoCampStands
            | CommandError::CampNotNear
            | CommandError::CampIsNear
            | CommandError::CampOnItsWay
            | CommandError::NobodyInCamp
            | CommandError::NobodyToSend
            | CommandError::NotStopped
            | CommandError::NotWanted
            | CommandError::NeedsPardon
            | CommandError::NoBloodPrice
            | CommandError::Dead { .. }
            | CommandError::NoSpeaker
            | CommandError::DoesNotKnowLitany { .. }
            | CommandError::UnknownPlaceKey { .. }
            | CommandError::UnknownPersonKey { .. }
            | CommandError::UnknownTopic { .. }
            | CommandError::ActionFailed { .. }
            | CommandError::BadWait
            | CommandError::BadTimeScale
            | CommandError::CannotTravel { .. }
            | CommandError::CliffStopsAnimals
            | CommandError::PulleyCosts { .. }
            | CommandError::InCaravan
            | CommandError::NotInCaravan
            | CommandError::NoCaravan { .. }
            | CommandError::NotOnFoot
            | CommandError::NotOnARoad
            | CommandError::OffTheRoad
            | CommandError::NotOffRoad
            | CommandError::NotAlongRoad) => describe_the_rest(error, f),
        }
    }
}

impl std::error::Error for CommandError {}

/// What a merchant calls the good, in the middle of a sentence.
fn good_name(key: &str) -> String {
    trade_book()
        .good(key)
        .map_or_else(|| key.to_string(), |good| good.label.to_lowercase())
}

/// The error for a dialogue tree that points at a node it does not have.
pub(super) fn missing_node(key: &str) -> CommandError {
    CommandError::MissingNode(key.to_string())
}
