//! The words for what happened: one line of English for each [`Event`].
//!
//! Every front end shows events with these functions, so the rules tester
//! and the game read alike and a new event variant needs words in one place.
//! The match in [`event_line`] has no catch-all arm, so a new variant does
//! not compile until it is described here. Plain `String` building only: the
//! core stays engine-free.

use crate::apokrupha::rite_named;
use crate::character::fewest_coins;
use crate::combat::{
    ActorKey, Archetype, CombatEvent, Contact, FightCause, Grasp, Outcome as FightOutcome,
    ReasonTag, RiteHalf, Side, Struck, WhiffReason,
};
use crate::command::{
    LOST_COMPANION, MISSING_FOOD_FATIGUE, MISSING_WATER_HEALTH, MISSING_WOOD_RESILIENCE,
};
use crate::deeds::{Deed, FoeKind};
use crate::favor::{beyond_book, standing_name};
use crate::library::{text_book, TEXT_HOURS};
use crate::provisions::{Night, Portion};
use crate::staying::Answer;
use crate::tongues::level_name;
use crate::{
    Event, MemberFatigue, PersonId, Place, PlaceId, RevealSource, Tongue, Understanding, World,
    TALK_LEVEL,
};

mod dealings;
mod journey;
use dealings::*;
use journey::*;

/// What the player should know about the tongues of a talk with the person:
/// why there is little to say, or who interprets. `None` when they talk in a
/// tongue of their own.
pub fn tongue_note(world: &World, person: PersonId) -> Option<String> {
    match world.understanding(person) {
        Understanding::Unwritten | Understanding::Direct { .. } => None,
        Understanding::Through { interpreter, .. } => {
            Some(format!("{} interprets.", person_name(world, interpreter)))
        }
        Understanding::Pointing { .. } => {
            let sheet = world.person(person).and_then(|p| p.sheet.as_ref());
            let spoken: Vec<&str> = sheet
                .iter()
                .flat_map(|sheet| Tongue::ALL.map(|t| (t, sheet.tongue_level(t))))
                .filter(|(_, level)| *level >= TALK_LEVEL)
                .map(|(tongue, _)| tongue.name())
                .collect();
            let spoken = match spoken.split_last() {
                None => "no tongue you know of".to_string(),
                Some((last, [])) => last.to_string(),
                Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            };
            let name = person_name(world, person);
            Some(format!(
                "You have no tongue in common. {name} speaks {spoken}. Learn \
                 one to level {TALK_LEVEL}, or travel with someone who can \
                 interpret. Until then you can greet each other, and trade by \
                 pointing."
            ))
        }
    }
}

/// A sum of money in the fewest coins, such as "2 gold, 3 silver and
/// 5 copper". Nothing is "0 copper".
pub fn coins_text(copper: u32) -> String {
    let coins: Vec<String> = fewest_coins(copper)
        .into_iter()
        .map(|(coin, count)| format!("{count} {}", coin.label().to_lowercase()))
        .collect();
    if coins.is_empty() {
        return "0 copper".to_string();
    }
    list_text(&coins)
}

/// Several things in a row: "a", "a and b", "a, b and c". Nothing is "".
pub fn list_text<S: AsRef<str>>(things: &[S]) -> String {
    let things: Vec<&str> = things.iter().map(AsRef::as_ref).collect();
    match things.split_last() {
        None => String::new(),
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// One line of English for `event`, naming people and places from `world`.
pub fn event_line(world: &World, event: &Event) -> String {
    match event {
        event @ (Event::DebugApplied { .. }
        | Event::PlayerConfigured { .. }
        | Event::Departed { .. }
        | Event::DayPassed { .. }
        | Event::RoadEncounter { .. }
        | Event::MobsMet { .. }
        | Event::MobKilled { .. }
        | Event::MobSpared { .. }
        | Event::Offence { .. }
        | Event::CarcassSpoiled { .. }
        | Event::Gathered { .. }
        | Event::FlasksFilled { .. }
        | Event::LeaguestoneRead { .. }
        | Event::Harvested { .. }
        | Event::AteFromHand { .. }
        | Event::Tamed { .. }
        | Event::SpiritBanished { .. }
        | Event::KryptidBodySlain { .. }
        | Event::HauntStarted { .. }
        | Event::HauntReemerged { .. }
        | Event::HauntDormant { .. }
        | Event::RiteSpoken { .. }
        | Event::HauntEnded { .. }
        | Event::HorseKilled { .. }
        | Event::Traveled { .. }
        | Event::CampedOnRoad { .. }
        | Event::Arrived { .. }
        | Event::EnteredBy { .. }
        | Event::Walked { .. }
        | Event::WalkStarted { .. }
        | Event::ReachedCell { .. }
        | Event::Camped { .. }
        | Event::HaltedRough { .. }
        | Event::Rested { .. }) => road_line(world, event),
        event @ (Event::TaleStarted { .. }
        | Event::ActShown { .. }
        | Event::ActMinded { .. }
        | Event::GraveActWarned { .. }
        | Event::GraveActDone { .. }
        | Event::InsightGained { .. }
        | Event::FavorChanged { .. }
        | Event::TeachingFound { .. }
        | Event::TeachingTakenUp { .. }
        | Event::TeachingRenounced { .. }
        | Event::ProfaneRitePerformed { .. }
        | Event::ProfaneRiteSeen { .. }
        | Event::PenanceDone { .. }
        | Event::HealthRestored { .. }
        | Event::DeedDone { .. }
        | Event::Studied { .. }
        | Event::TextFound { .. }
        | Event::TextStudied { .. }
        | Event::ScholarTaskDone { .. }
        | Event::BecameScholar { .. }
        | Event::TongueLearned { .. }
        | Event::SkillRaised { .. }
        | Event::LevelTaken { .. }
        | Event::ResilienceRestored { .. }) => growth_line(world, event),
        event @ (Event::WatchSet { .. }
        | Event::JobSet { .. }
        | Event::Cooked { .. }
        | Event::Tended { .. }
        | Event::Scouted { .. }
        | Event::GoingChosen { .. }
        | Event::SentOut { .. }
        | Event::WaitedFor { .. }
        | Event::CameBack { .. }
        | Event::LeaguestoneReached { .. }
        | Event::CampedAtLeaguestone
        | Event::CampWarded
        | Event::PackedUp { .. }
        | Event::SleptOutside { .. }
        | Event::Slept { .. }
        | Event::JournalWritten { .. }
        | Event::RecruitOffered { .. }
        | Event::Recruited { .. }
        | Event::TravelModeChanged { .. }
        | Event::CrossingStateChanged { .. }
        | Event::CrossingRevealed { .. }
        | Event::AreaRevealed { .. }
        | Event::PlaceMarked { .. }
        | Event::MarkRemoved { .. }
        | Event::CrossedCountry { .. }
        | Event::Dismissed { .. }) => camp_line(world, event),
        event @ (Event::ConversationOpened { .. }
        | Event::FlagSet { .. }
        | Event::FlagCleared { .. }
        | Event::ItemGiven { .. }
        | Event::ItemTaken { .. }
        | Event::CoinsPaid { .. }
        | Event::ItemGranted { .. }
        | Event::LitanyTaught { .. }
        | Event::CombatStarted { .. }
        | Event::FightBegan { .. }
        | Event::FightRound { .. }
        | Event::FightEnded { .. }
        | Event::RecruitableChanged { .. }
        | Event::Said { .. }
        | Event::ConversationEnded { .. }
        | Event::TooHostileToTalk { .. }
        | Event::HostilityChanged { .. }
        | Event::FactionHeadChanged { .. }
        | Event::RoleAssigned { .. }
        | Event::RoleRemoved { .. }
        | Event::FactionActiveChanged { .. }
        | Event::CrimeRecorded { .. }) => talk_line(world, event),
        event @ (Event::QuestStarted { .. }
        | Event::QuestStageChanged { .. }
        | Event::ObjectiveDone { .. }
        | Event::QuestEnded { .. }
        | Event::QuestRevealed { .. }
        | Event::QuestSignal { .. }
        | Event::TopicAdded { .. }
        | Event::TopicRemoved { .. }
        | Event::QuestLoopStopped
        | Event::JoinedFaction { .. }
        | Event::LeftFaction { .. }
        | Event::FactionFormed { .. }
        | Event::FatesDue { .. }
        | Event::AnimalBought { .. }
        | Event::TurnedLoose { .. }
        | Event::PulleyPaid { .. }
        | Event::WagonLeft { .. }
        | Event::WagonLost
        | Event::CaravanJoined { .. }
        | Event::CaravanLeft { .. }
        | Event::CaravanDefended { .. }
        | Event::WaresShown { .. }
        | Event::StallShut { .. }
        | Event::Traded { .. }) => quest_and_trade_line(world, event),
        event @ (Event::Robbed { .. }
        | Event::Captured { .. }
        | Event::Held { .. }
        | Event::RansomSent { .. }
        | Event::EscapeFailed { .. }
        | Event::Freed { .. }
        | Event::StoppedByGuards { .. }
        | Event::StoppedByRobbers { .. }
        | Event::Dead { .. }
        | Event::Sold { .. }
        | Event::BoughtBack { .. }
        | Event::Forgot { .. }
        | Event::WentOnAlone { .. }
        | Event::DoneAtNight { .. }
        | Event::WalkedOut { .. }
        | Event::AsksToSpeak { .. }
        | Event::CompanionAnswered { .. }
        | Event::WagesPaid { .. }
        | Event::WagesMissed { .. }
        | Event::CampLeft { .. }
        | Event::CampJoined { .. }
        | Event::CampSentFor { .. }
        | Event::CampArrived { .. }
        | Event::Hired { .. }
        | Event::BandLetGo { .. }
        | Event::BandHandedOver { .. }
        | Event::BandLeaves { .. }
        | Event::PutInCharge { .. }
        | Event::WarnedAtCamp { .. }
        | Event::QuestReopened { .. }
        | Event::CaptiveGone { .. }
        | Event::RobbersPaid { .. }
        | Event::BloodPricePaid { .. }
        | Event::Spared { .. }) => held_and_hired_line(world, event),
        event @ (Event::WoundTaken { .. }
        | Event::WoundHealed { .. }
        | Event::Killed { .. }
        | Event::Attacked { .. }
        | Event::CrimeResolved { .. }
        | Event::AttitudeChanged { .. }
        | Event::Equipped { .. }
        | Event::Unequipped { .. }
        | Event::Dropped { .. }
        | Event::Used { .. }
        | Event::EffectFired { .. }
        | Event::PlaceAdded { .. }
        | Event::ScheduleChanged { .. }
        | Event::Waited { .. }
        | Event::Stepped { .. }
        | Event::TimeModeChanged { .. }
        | Event::TimeScaleChanged { .. }) => body_and_clock_line(world, event),
    }
}

/// A site's name in `place`, or "an unknown spot".
pub fn site_name(place: Option<&Place>, id: crate::SiteId) -> &str {
    place
        .and_then(|p| p.site(id))
        .map_or("an unknown spot", |s| s.name.as_str())
}

/// Where a reveal came from, as the end of a sentence.
pub fn reveal_source(world: &World, source: &RevealSource) -> String {
    match source {
        RevealSource::Direct => String::new(),
        RevealSource::Item { item } => format!(", from the {item}"),
        RevealSource::Dialogue { person } => format!(", from {}", person_name(world, *person)),
    }
}

/// The quest's name, or its key when the world has no such quest.
pub fn quest_name<'a>(world: &'a World, key: &'a str) -> &'a str {
    world.quest(key).map_or(key, |q| q.name.as_str())
}

/// A deed as the journal has it, to follow "A deed: ".
pub fn deed_text(world: &World, deed: &Deed) -> String {
    match deed {
        Deed::Quest(key) => {
            let name = world.quest(key).map_or(key.as_str(), |q| q.name.as_str());
            format!("saw \"{name}\" to its end")
        }
        Deed::TempleCity(key) => {
            let place = world.places.iter().find(|place| place.key == *key);
            let name = place.map_or(key.as_str(), |place| place.name.as_str());
            format!("reached the temple city of {name}")
        }
        Deed::Foe(kind) => {
            let foe = match kind {
                FoeKind::Mob(mob) => mob.name().to_lowercase(),
                FoeKind::Person(Archetype::Raider) => "bandit".to_string(),
                FoeKind::Person(Archetype::Guard) => "guard".to_string(),
                FoeKind::Person(_) => "brawler".to_string(),
            };
            format!("came through a first fight with a {foe}")
        }
        Deed::Tongue { tongue, level } => {
            format!("studied {} up to {}", tongue.name(), level_name(*level))
        }
        Deed::Spirit(mob) => format!(
            "banished a {} for the first time",
            mob.name().to_lowercase()
        ),
    }
}

/// A person's name, or "someone" when the world has no such person.
pub fn person_name(world: &World, id: PersonId) -> &str {
    world.person(id).map_or("someone", |p| p.name.as_str())
}

/// Where a camp stands, after "camp": beside the road, or at a place.
fn camp_spot(world: &World, at: PlaceId, on_road: bool) -> String {
    if on_road {
        "beside the road".to_string()
    } else {
        format!("at {}", world.place_name(at))
    }
}

/// What a night's camp used, and the penalty for each thing it lacked.
pub fn camp_note(night: &Night) -> String {
    night_note(night, false)
}

/// [`camp_note`], or the same for a `rough` halt, which burns nothing.
fn night_note(night: &Night, rough: bool) -> String {
    let mut note = String::new();
    let used: Vec<String> = [
        (night.food, "food"),
        (night.water, "water"),
        (night.wood, "wood"),
    ]
    .into_iter()
    .filter(|(share, _)| share.had > 0)
    .map(|(share, what)| format!("{} {what}", share.had))
    .collect();
    if !used.is_empty() {
        note.push_str(&format!(" Uses {}.", used.join(", ")));
    }
    let mut lacks = |share: Portion, what: &str, none: &str, whole: u32, of: &str| {
        let cost = share.cost(whole);
        match share {
            share if share.is_full() => {}
            Portion { had: 0, .. } => note.push_str(&format!(" {none}: {cost} {of}.")),
            Portion { had, need } => {
                note.push_str(&format!(" {what} for {had} of {need}: {cost} {of}."));
            }
        }
    };
    lacks(
        night.food,
        "Food",
        "No food",
        MISSING_FOOD_FATIGUE,
        "fatigue",
    );
    lacks(
        night.water,
        "Water",
        "No water",
        MISSING_WATER_HEALTH,
        "health",
    );
    if rough {
        note.push_str(&format!(" No fire: {MISSING_WOOD_RESILIENCE} resilience."));
    } else {
        let (what, none) = ("Fires", "No wood for a fire");
        lacks(
            night.wood,
            what,
            none,
            MISSING_WOOD_RESILIENCE,
            "resilience",
        );
    }
    match night.shelter {
        share if share.is_full() => {}
        Portion { had: 0, .. } => note.push_str(" No tents: a poor night's rest."),
        Portion { had, need } => {
            note.push_str(&format!(" Tents for {had} of {need}: a poor night's rest."));
        }
    }
    note
}

/// Each member's fatigue after a stretch, as the end of a sentence.
pub fn fatigue_note(world: &World, fatigue: &[MemberFatigue]) -> String {
    if fatigue.is_empty() {
        return String::new();
    }
    let parts = fatigue
        .iter()
        .map(|entry| format!("{} {}", person_name(world, entry.person), entry.fatigue))
        .collect::<Vec<_>>()
        .join(", ");
    format!(" Fatigue: {parts}.")
}

/// A role's name in a faction, or its key if the faction doesn't know it.
pub fn role_name(world: &World, faction: &crate::FactionId, role: &crate::RoleId) -> String {
    world
        .faction(faction)
        .and_then(|f| f.role(role))
        .map_or_else(|| role.key().to_string(), |r| r.name)
}

/// One line for a fight beat, or `None` for an event the playback shows
/// without words (moves, timing, the round's bookkeeping). `name` gives a
/// fighter's name by key, so a front end can use the names on its board.
///
/// The match has no catch-all arm, so a new combat event does not compile
/// until it is either described or marked silent here.
pub fn combat_line(event: &CombatEvent, name: &dyn Fn(ActorKey) -> String) -> Option<String> {
    let line = match event {
        CombatEvent::AttackResolved {
            attacker,
            target,
            hit,
            damage,
            struck,
            contact,
        } => {
            let (a, t) = (name(*attacker), name(*target));
            match (*hit, struck) {
                (false, _) => format!("{a} misses {t}."),
                (true, Struck::Health) if *contact == Contact::Glancing => {
                    format!("{a}'s blow glances off {t} for {damage}.")
                }
                (true, Struck::Health) if *contact == Contact::Guarded => {
                    format!("{t} blocks {a}'s blow and takes {damage}.")
                }
                (true, Struck::Health) => format!("{a} hits {t} for {damage}."),
                (true, Struck::Resilience) => format!("{a} drains {damage} resilience from {t}."),
                (true, Struck::MountHealth) => format!("{a} hits {t}'s horse for {damage}."),
                (true, Struck::MountResilience) => {
                    format!("{a} drains {damage} resilience from {t}'s horse.")
                }
            }
        }
        CombatEvent::StrikeWhiffed {
            attacker,
            target,
            reason,
        } => {
            let (a, t) = (name(*attacker), name(*target));
            match reason {
                WhiffReason::OutOfReach => format!("{a} swings at {t}, who is out of reach."),
                WhiffReason::PassedThrough => format!("{a}'s blow passes through {t}."),
                WhiffReason::Bound => format!("{a} is held, and cannot reach for {t}."),
            }
        }
        CombatEvent::RiteResolved {
            actor,
            target,
            half,
            correct,
        } => {
            let (a, t) = (name(*actor), name(*target));
            let words = crate::rites::litany();
            match (half, *correct) {
                (RiteHalf::Naming, true) => {
                    format!("{a} speaks the litany over {t}: “{}”", words.litany)
                }
                (RiteHalf::Reversal, true) => {
                    format!("{a} turns the litany on {t}: “{}”", words.reversal)
                }
                (RiteHalf::Naming, false) => format!("{a} stumbles over the litany against {t}."),
                (RiteHalf::Reversal, false) => {
                    format!("{a} stumbles over the reversal against {t}.")
                }
            }
        }
        CombatEvent::Bound { actor, by, .. } => {
            format!("{} is bound to {}.", name(*actor), name(*by))
        }
        CombatEvent::Unbound { actor } => format!("Nothing holds {} now.", name(*actor)),
        CombatEvent::RiteUnmoved { target, why, .. } => {
            format!("{} does not answer. {}", name(*target), why.line())
        }
        CombatEvent::NameCalled { actor, target, .. } => {
            format!(
                "{} calls {} by name, and they answer.",
                name(*actor),
                name(*target)
            )
        }
        CombatEvent::NameUnanswered { actor, target } => {
            format!(
                "{} calls for {}, who does not answer.",
                name(*actor),
                name(*target)
            )
        }
        CombatEvent::Warded { actor, .. } => format!("{} raises a ward.", name(*actor)),
        CombatEvent::Banished { actor } => format!("{} is banished.", name(*actor)),
        CombatEvent::MountKilled { rider } => {
            format!("{}'s horse is killed, and they are thrown.", name(*rider))
        }
        CombatEvent::MountBolted { rider } => format!("{}'s horse bolts.", name(*rider)),
        CombatEvent::Dismounted { actor } => {
            format!("{} gets down from the horse.", name(*actor))
        }
        CombatEvent::WeaponWornOut { actor } => {
            format!("{}'s weapon is worn out.", name(*actor))
        }
        CombatEvent::Downed { actor } => format!("{} is down.", name(*actor)),
        CombatEvent::Fled { actor } => format!("{} runs from the fight.", name(*actor)),
        CombatEvent::Yielded { actor } => format!("{} gives up.", name(*actor)),
        CombatEvent::Grappled { by, who, how } => {
            let (a, t) = (name(*by), name(*who));
            match how {
                Grasp::Taken => format!("{a} takes hold of {t}."),
                Grasp::Slipped => format!("{t} slips out of {a}'s grasp."),
                Grasp::BrokeFree => format!("{t} breaks free."),
                Grasp::Thrown => format!("{a} throws {t} down."),
                Grasp::LetGo => format!("{a} lets go of {t}."),
            }
        }
        CombatEvent::YieldRefused { actor, .. } => {
            format!("{} tries to give up and is refused.", name(*actor))
        }
        CombatEvent::Wounded { actor, severity } => {
            format!("{} takes a {} wound.", name(*actor), severity.name())
        }
        CombatEvent::SubStepBegan { .. }
        | CombatEvent::ConditionFired { .. }
        | CombatEvent::AttackStarted { .. }
        | CombatEvent::Moved { .. }
        | CombatEvent::RiteStarted { .. }
        | CombatEvent::TargetGone { .. }
        | CombatEvent::MoveBlocked { .. }
        | CombatEvent::RoundEnded { .. }
        | CombatEvent::FightOver { .. } => return None,
    };
    Some(line)
}
