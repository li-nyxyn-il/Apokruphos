//! The words for each refusal, by family, that `CommandError` shows.

use super::*;

/// The words for refusals about places, travel, people, factions and crimes.
pub(super) fn describe_world_and_travel(
    error: &CommandError,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    match error {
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
        CommandError::BlankMark => write!(f, "a mark on the map needs a key and a name"),
        CommandError::UnknownMark(key) => write!(f, "there is no mark \"{key}\" on the map"),
        CommandError::UnknownCrossing(key) => write!(f, "there is no crossing \"{key}\""),
        CommandError::CrossingClosed(key) => {
            write!(f, "the crossing \"{key}\" is closed to the party")
        }
        CommandError::Overloaded { load, limit } => write!(
            f,
            "the party carries {} too much to set off ({load} of {limit}); sell or drop something first",
            load.saturating_sub(*limit)
        ),
        CommandError::NotInTheWild => write!(f, "that is done out in the wild, not in a town"),
        CommandError::NothingToRead => write!(f, "there is nothing to read there"),
        CommandError::NothingToGather => write!(f, "there is nothing to gather there now"),
        CommandError::NeverTame(mob) => {
            write!(f, "the {} cannot be tamed", mob.name().to_lowercase())
        }
        CommandError::ShiesFromYou { mob, rank } => write!(
            f,
            "the {} shies from your hand; taming one takes rank {rank} of Animal Handling",
            mob.name().to_lowercase()
        ),
        CommandError::NothingToFeed(mob) => write!(
            f,
            "you have no food to hold out to the {}",
            mob.name().to_lowercase()
        ),
        CommandError::OnAnErrand(id) => write!(f, "person {} is out on an errand", id.0),
        CommandError::DoesNotHunt(id) => write!(f, "person {} does not hunt", id.0),
        CommandError::NobodySent => write!(f, "nobody was named to be sent"),
        CommandError::NobodyOut => write!(f, "nobody is out on an errand"),
        CommandError::NoErrand(id) => write!(f, "person {} is on no such errand", id.0),
        CommandError::NoRoomInPacks => write!(f, "the party can carry no more"),
        CommandError::FlasksFull => write!(f, "every flask is full"),
        CommandError::NoRain => write!(f, "there is no rain to catch"),
        CommandError::NoCarcass => write!(f, "the carcass is gone"),
        CommandError::NoMeat => write!(f, "there is no meat to take from it"),
        CommandError::PartOfAStory(name) => {
            write!(f, "\"{name}\" may matter later, so the party keeps it")
        }
        CommandError::AreaTooLarge => write!(
            f,
            "an area to reveal may be at most {MAX_AREA_SIDE} cells across"
        ),
        CommandError::NotHere => write!(f, "they are not here"),
        _ => unreachable!("describe_world_and_travel is only called for its own errors"),
    }
}

/// The words for refusals about fights, evenings, hiring, haunts, plans and the road.
pub(super) fn describe_fights_and_camp(
    error: &CommandError,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    match error {
        CommandError::PylgrymDead => {
            write!(f, "the Pylgrym is dead, and this telling is over")
        }
        CommandError::InFight => {
            write!(f, "a fight is on: that must wait until it is over")
        }
        CommandError::NotInAFight => {
            write!(
                f,
                "there is no time for that in a fight: only for what is in the hands"
            )
        }
        CommandError::NoOtherWeapon => {
            write!(f, "there is no other weapon in your packs")
        }
        CommandError::NoFight => write!(f, "there is no fight"),
        CommandError::StillNear(cells) => {
            let metres = cells * 2;
            write!(f, "they still fight, or are not {metres} metres off yet")
        }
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
        _ => unreachable!("describe_fights_and_camp is only called for its own errors"),
    }
}

/// The words for refusals about faith, study, camping and trade.
pub(super) fn describe_faith_study_trade(
    error: &CommandError,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    match error {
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
            write!(
                f,
                "that costs {}, more than the party has",
                coins_text(*copper)
            )
        }
        CommandError::MerchantCannotPay { copper, .. } => {
            write!(f, "they have only {} to pay with", coins_text(*copper))
        }
        _ => unreachable!("describe_faith_study_trade is only called for its own errors"),
    }
}

/// The words for refusals about items, talk, quests, factions and captivity.
pub(super) fn describe_items_talk_quests(
    error: &CommandError,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    match error {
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
        _ => unreachable!("describe_items_talk_quests is only called for its own errors"),
    }
}

/// The words for refusals about rescue, camps, litanies, the clock and caravans.
pub(super) fn describe_the_rest(error: &CommandError, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match error {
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
            write!(
                f,
                "there is nobody to send from here; it takes a town or a village"
            )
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
        CommandError::NotOnFoot => write!(f, "that way is on foot only"),
        CommandError::NotOnARoad => write!(f, "there is no road here to step off"),
        CommandError::OffTheRoad => write!(f, "the party is off the road"),
        CommandError::NotOffRoad => write!(f, "the party is not off the road"),
        CommandError::NotAlongRoad => {
            write!(
                f,
                "the walk must end further along the road, and not past its end"
            )
        }
        _ => unreachable!("describe_the_rest is only called for its own errors"),
    }
}
