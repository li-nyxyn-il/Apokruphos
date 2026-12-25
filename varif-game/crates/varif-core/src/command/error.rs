//! Why a command was refused.

use super::*;
use crate::character::SheetError;
use crate::favor::Beyond;
use crate::text::coins_text;
use crate::trade::{trade_book, ShutWhy};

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
    /// Nobody in the fight would take a blood price, or not any more.
    NoBloodPrice,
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
    /// Walking a road cell by cell is on foot only for now.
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
            CommandError::DebugRefused(why) => write!(f, "debug: {why}"),
            CommandError::UnknownPlace(id) => write!(f, "there is no place with id {}", id.0),
            CommandError::AlreadyThere => write!(f, "the party is already there"),
            CommandError::NoRoad { .. } => write!(f, "no road leads there from here"),
            CommandError::EmptyJournalEntry => write!(f, "a journal entry needs some words"),
            CommandError::EmptyPlayerName => write!(f, "the character needs a name"),
            CommandError::BadSheet(error) => write!(f, "{error}"),
            CommandError::JourneyStarted => write!(f, "the journey has already started"),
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
            CommandError::NotInParty(id) => write!(f, "person {} is not in the party", id.0),
            CommandError::AlreadyInParty => write!(f, "they are already in the party"),
            CommandError::TooManyToGo => write!(
                f,
                "no more than {} can go with you",
                crate::company::GO_WITH
            ),
            CommandError::CompanyApart => write!(
                f,
                "you can choose who goes with you in camp, on the road, at a gate or at an inn with room for you all"
            ),
            CommandError::NotFollowing => write!(f, "they are not following the party"),
            CommandError::BlankCrossing => write!(f, "a crossing to reveal needs a key"),
            CommandError::UnknownCrossing(key) => write!(f, "there is no crossing \"{key}\""),
            CommandError::CrossingClosed(key) => {
                write!(f, "the crossing \"{key}\" is closed to the party")
            }
            CommandError::Overloaded { load, limit } => write!(
                f,
                "the party carries {} too much to set off ({load} of {limit}); sell or drop something first",
                load.saturating_sub(*limit)
            ),
            CommandError::PartOfAStory(name) => {
                write!(f, "\"{name}\" may matter later, so the party keeps it")
            }
            CommandError::AreaTooLarge => write!(
                f,
                "an area to reveal may be at most {MAX_AREA_SIDE} cells across"
            ),
            CommandError::NotHere => write!(f, "they are not here"),
            CommandError::PylgrymDead => {
                write!(f, "the Pylgrym is dead, and this telling is over")
            }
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
            CommandError::EveningSpent => write!(f, "the evening is spent"),
            CommandError::NoEvening => write!(f, "there is no evening on a rough halt"),
            CommandError::CannotPart => write!(f, "nobody can go off alone from here"),
            CommandError::NobodyToHire => {
                write!(f, "there is nobody here looking for work")
            }
            CommandError::NoBand => write!(f, "nobody was hired under them"),
            CommandError::BandElsewhere => {
                write!(f, "their people are not where these are")
            }
            CommandError::NothingNew => write!(f, "nobody has anything new to say tonight"),
            CommandError::WatchNeedsFire => {
                write!(f, "a night watch needs a fire, and the party has no wood")
            }
            CommandError::RiteTriedTonight => {
                write!(f, "a spirit hears one rite a night; try again tomorrow")
            }
            CommandError::RiteUnheard(why) => write!(f, "{}", why.line().trim_end_matches('.')),
            CommandError::NotHaunted => write!(f, "nothing haunts the player"),
            CommandError::NotAKraiark(id) => write!(f, "person {} is not a Kraiark", id.0),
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
            CommandError::UnknownGraveAct(key) => write!(f, "there is no grave act \"{key}\""),
            CommandError::UnknownInsight(key) => write!(f, "there is no Insight \"{key}\""),
            CommandError::NoTeaching(beyond) => write!(
                f,
                "you have found no Apokruphal teaching of {}",
                beyond.title()
            ),
            CommandError::AlreadyAdheres(beyond) => write!(
                f,
                "you adhere to the Apokruphal teaching of {} already",
                beyond.title()
            ),
            CommandError::NothingToRenounce => {
                write!(f, "there is no teaching to renounce here")
            }
            CommandError::NoProfaneRite(beyond) => write!(
                f,
                "there is no profane rite of {} you can perform here and now",
                beyond.title()
            ),
            CommandError::UnknownText(key) => write!(f, "there is no text \"{key}\""),
            CommandError::CannotStudyText => {
                write!(f, "there is nothing to study in it here and now")
            }
            CommandError::NotYetScholar(tongue) => write!(
                f,
                "you cannot become a Scholar of {} here and now",
                tongue.name()
            ),
            CommandError::NoPenanceHere => {
                write!(f, "there is no penance to do here")
            }
            CommandError::SkillLocked(lock) => match lock {
                SkillLock::NoPoints => write!(f, "there is no skill point to spend"),
                SkillLock::Mastered(skill) => {
                    write!(f, "{} has no higher rank", skill.name())
                }
                SkillLock::TooLow { opens_at } => {
                    write!(f, "the next rank opens at level {opens_at}")
                }
            },
            CommandError::NobodyTeaches(tongue) => {
                write!(f, "nobody here can teach {}", tongue.name())
            }
            CommandError::NothingToLearn(tongue) => {
                write!(f, "study can teach no more {}", tongue.name())
            }
            CommandError::AlreadyStudied => write!(f, "one lesson a day is enough"),
            CommandError::TooTiredToStudy => write!(f, "too tired to study tonight"),
            CommandError::StillCamped => write!(f, "the party must pack up first"),
            CommandError::CampTooSmall => write!(f, "that camp is too small for the party"),
            CommandError::CannotCampInTown => {
                write!(f, "the party cannot camp inside a town or temple city")
            }
            CommandError::CannotAfford => write!(f, "the party does not have the coins to pay"),
            CommandError::NotAMerchant(id) => write!(f, "person {} is not a merchant", id.0),
            CommandError::WillNotTrade(_) => write!(f, "they will not deal with you"),
            CommandError::StallShut { why, .. } => write!(f, "{why}"),
            CommandError::EmptyDeal => write!(f, "there is nothing in the deal"),
            CommandError::UnknownGood(key) => write!(f, "there is no good \"{key}\""),
            CommandError::NotDealtIn { good, .. } => {
                write!(f, "they do not deal in {}", good_name(good))
            }
            CommandError::NotEnoughStock { good, left: 0 } => {
                write!(f, "there is no {} left", good_name(good))
            }
            CommandError::NotEnoughStock { good, left } => {
                write!(f, "there are only {left} left of {}", good_name(good))
            }
            CommandError::NotWorthACopper(good) => {
                write!(f, "one {} is not worth a copper to them", good_name(good))
            }
            CommandError::PriceTooHigh { copper } => {
                write!(f, "that costs {}, more than the party has", coins_text(*copper))
            }
            CommandError::MerchantCannotPay { copper, .. } => {
                write!(f, "they have only {} to pay with", coins_text(*copper))
            }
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
            CommandError::Essential(_) => write!(f, "{NOT_BY_YOU}"),
            CommandError::Held => write!(f, "you are held captive"),
            CommandError::NotHeld => write!(f, "nobody holds you"),
            CommandError::ChosenToday => write!(f, "not again before dawn"),
            CommandError::RansomSent => write!(f, "word has already gone out for a ransom"),
            CommandError::NoRansom => write!(f, "they would not pay, or not in time"),
            CommandError::NobodyToTalkTo => write!(f, "there is nobody to talk to"),
            CommandError::NothingOwed => write!(f, "you owe them nothing"),
            CommandError::Stopped => write!(f, "they want an answer first"),
            CommandError::NotForSale => write!(f, "nobody here would buy them"),
            CommandError::OutOfReach => write!(f, "they are out of reach"),
            CommandError::NobodyToGuard => {
                write!(f, "nobody is free to watch a captive")
            }
            CommandError::NoBodyHere => write!(f, "there is no body here to tend"),
            CommandError::NothingToCarryThem => write!(f, "it takes a wagon or a spare horse"),
            CommandError::NobodyToTakeThem => write!(f, "none of their own people are here"),
            CommandError::NoRockHere => write!(f, "there is no rock here for a tomb"),
            CommandError::NoKraiarkHere => write!(f, "there is no Kraiark here"),
            CommandError::NothingToTake => write!(f, "they carried nothing"),
            CommandError::TooYoungToHold => write!(f, "you do not take children captive"),
            CommandError::NotACaptive => write!(f, "you do not hold them"),
            CommandError::NobodyAsks => write!(f, "nobody is asking that"),
            CommandError::NotStaying(id) => write!(f, "person {} would not stay", id.0),
            CommandError::NoCampToLeave => write!(f, "a rough halt is no camp to leave standing"),
            CommandError::CampStandsElsewhere => {
                write!(f, "you have left a camp standing already")
            }
            CommandError::NoCampStands => write!(f, "you have no camp standing"),
            CommandError::CampNotNear => write!(f, "the camp is too far from here"),
            CommandError::CampIsNear => write!(f, "your camp stands close by"),
            CommandError::CampOnItsWay => write!(f, "they are on their way already"),
            CommandError::NobodyInCamp => write!(f, "there is nobody in the camp to come"),
            CommandError::NobodyToSend => {
                write!(f, "there is nobody to send from here; it takes a town or a village")
            }
            CommandError::NotStopped => write!(f, "nobody has stopped you"),
            CommandError::NotWanted => write!(f, "the law here has nothing against you"),
            CommandError::NeedsPardon => write!(f, "no price answers for that; it takes a pardon"),
            CommandError::NoBloodPrice => write!(f, "no price would stop them"),
            CommandError::Dead(id) => write!(f, "person {} is dead", id.0),
            CommandError::NoSpeaker => write!(f, "this action needs someone to talk to"),
            CommandError::DoesNotKnowLitany(id) => {
                write!(f, "person {} does not know the litany", id.0)
            }
            CommandError::UnknownPlaceKey(key) => write!(f, "there is no place \"{key}\""),
            CommandError::UnknownPersonKey(key) => write!(f, "there is no person \"{key}\""),
            CommandError::UnknownTopic(id) => write!(f, "there is no topic \"{id}\""),
            CommandError::ActionFailed(why) => {
                write!(f, "the choice could not be carried out: {why}")
            }
            CommandError::BadWait => write!(f, "wait from 1 to 24 hours"),
            CommandError::BadTimeScale => write!(f, "the time scale must be from 1 to 60"),
            CommandError::CannotTravel(missing) => write!(f, "{missing}"),
            CommandError::CliffStopsAnimals => write!(
                f,
                "horses, oxen and wagons can't go up or down the cliff: sell them at the \
                 stables here, or let them go"
            ),
            CommandError::PulleyCosts { copper } => write!(
                f,
                "the pulleys take {} for the party's goods, and it does not have that",
                coins_text(*copper)
            ),
            CommandError::InCaravan => write!(
                f,
                "the caravan keeps to its own road; leave it first, and lose your places"
            ),
            CommandError::NotInCaravan => write!(f, "the party is not with a caravan"),
            CommandError::NoCaravan(to) => write!(f, "no caravan leaves here today for {to}"),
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
