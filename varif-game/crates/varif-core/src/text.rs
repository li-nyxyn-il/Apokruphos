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
    ActorKey, Archetype, CombatEvent, FightCause, Outcome as FightOutcome, ReasonTag, RiteHalf,
    Side, Struck, WhiffReason,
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
        Event::DebugApplied { what } => format!("[debug] {what}"),
        Event::PlayerConfigured { name, .. } => format!("{name} sets out on the Pylgrymage."),
        Event::Departed { from, to, .. } => format!(
            "The party leaves {} for {}.",
            world.place_name(*from),
            world.place_name(*to)
        ),
        Event::DayPassed { date } => format!("  {date}"),
        // One forced in a town has the town at both ends of its road.
        Event::RoadEncounter { from, to, .. } if from == to => {
            format!(
                "  Something meets the party in {}.",
                world.place_name(*from)
            )
        }
        Event::RoadEncounter { .. } => "  Something meets the party on the road.".to_string(),
        Event::MobsMet {
            mob,
            count,
            hostile,
        } => {
            let mood = if *hostile {
                "and they mean harm"
            } else {
                "keeping their distance"
            };
            format!("  {count} {} on the road, {mood}.", mob.name())
        }
        Event::MobKilled { mob, .. } => {
            format!("The {} is killed. Its carcass lies here.", mob.name())
        }
        Event::MobSpared { mob, .. } => format!("The {} limps away.", mob.name()),
        Event::Offence { mob, patron, .. } => {
            let who = match patron {
                crate::Patron::God(name) => name.clone(),
                crate::Patron::Faction(id) => world
                    .faction(id)
                    .map_or_else(|| id.key().to_string(), |f| f.name.clone()),
            };
            format!("Killing the {} offends {who}.", mob.name())
        }
        Event::CarcassSpoiled { mob, .. } => format!("The {} carcass has spoiled.", mob.name()),
        Event::SpiritBanished { mob, .. } => format!("The {} is banished.", mob.name()),
        Event::KryptidBodySlain { mob, .. } => format!(
            "The {}'s body is slain, but its spirit is not ended.",
            mob.name()
        ),
        Event::HauntStarted { mob, source, .. } => format!(
            "The {} haunts you now, after {}. You feel less able to shrug things off.",
            mob.name(),
            source.name()
        ),
        Event::HauntReemerged { mob, .. } => {
            format!("The {} that haunts you joins the fight.", mob.name())
        }
        Event::HauntDormant { mob, .. } => {
            format!("The {} falls quiet, but it still haunts you.", mob.name())
        }
        Event::RiteSpoken {
            speaker,
            mob,
            correct,
            ..
        } => {
            let who = person_name(world, *speaker);
            let spirit = mob.name();
            if *correct {
                format!("{who} speaks the rite over the {spirit} without a mistake.")
            } else {
                format!("{who} makes a mistake in the rite, and the {spirit} wakes.")
            }
        }
        Event::HauntEnded { mob, .. } => {
            format!("The {} that haunted you is laid to rest.", mob.name())
        }
        Event::HorseKilled { rider, name } => {
            format!(
                "{name}, the horse of {}, is killed.",
                person_name(world, *rider)
            )
        }
        Event::Traveled {
            to,
            distance,
            left,
            time,
            fatigue,
            ..
        } => {
            let stop = if left.is_zero() {
                String::new()
            } else {
                format!(" It stops with {left} left to {}.", world.place_name(*to))
            };
            format!(
                "The party travels {distance} in {time}.{stop}{}",
                fatigue_note(world, fatigue)
            )
        }
        Event::CampedOnRoad { .. } => {
            "The party makes camp beside the road. An hour passes.".to_string()
        }
        Event::Arrived { at, .. } => format!("The party arrives at {}.", world.place_name(*at)),
        Event::EnteredBy { at, gate, .. } => {
            format!("It comes in by the {}.", site_name(world.place(*at), *gate))
        }
        Event::Walked { at, from, to, .. } => {
            let place = world.place(*at);
            match from {
                Some(from) => format!(
                    "The party walks from the {} to the {}.",
                    site_name(place, *from),
                    site_name(place, *to)
                ),
                None => format!("The party walks to the {}.", site_name(place, *to)),
            }
        }
        Event::WalkStarted { cells, minutes, .. } => {
            format!("The party sets off across the town, {cells} cells, about {minutes} minutes.")
        }
        Event::ReachedCell { cell, .. } => {
            format!("The party stops at cell ({}, {}).", cell.0, cell.1)
        }
        Event::Camped { at, .. } => {
            format!(
                "The party makes camp at {}. An hour passes.",
                world.place_name(*at)
            )
        }
        Event::HaltedRough { at, on_road, .. } => format!(
            "The party lies down where it is {}, with no tents and no fire.",
            camp_spot(world, *at, *on_road)
        ),
        Event::Rested {
            rough: true,
            night,
            fatigue,
            ..
        } => format!(
            "The party sleeps badly for eight hours.{}{}",
            night_note(night, true),
            fatigue_note(world, fatigue)
        ),
        Event::Rested {
            at,
            on_road,
            fatigue,
            night,
            ..
        } => format!(
            "The party sleeps eight hours in camp {}.{}{}",
            camp_spot(world, *at, *on_road),
            camp_note(night),
            fatigue_note(world, fatigue)
        ),
        Event::TaleStarted { text, tone, .. } => {
            format!("People will tell of it: you {text} ({}).", tone.name())
        }
        Event::ActShown { done } => format!("{}.", done.act.name()),
        Event::ActMinded {
            person, by, seen, ..
        } => {
            let much = if by.abs() >= crate::cares::GRAVE_CARE {
                "much "
            } else {
                ""
            };
            let more = if *by > 0 { "better" } else { "less" };
            let how = if *seen { "saw that" } else { "has heard of it" };
            format!(
                "{} {how}, and thinks {much}{more} of you.",
                person_name(world, *person)
            )
        }
        Event::GraveActWarned { act } => format!(
            "{} Choose it again if you mean it.",
            world.conscience(act).unwrap_or_default()
        ),
        Event::GraveActDone { act } => match beyond_book().grave_act(act) {
            Some((_, act)) => format!("You {}.", act.act),
            None => "You did something grave.".to_string(),
        },
        Event::InsightGained { insight } => match beyond_book().insight(insight) {
            Some(insight) if !insight.text.trim().is_empty() => insight.text.clone(),
            Some(insight) => format!(
                "You come to understand something of {}.",
                insight.beyond.title()
            ),
            None => "You come to understand something.".to_string(),
        },
        Event::FavorChanged { beyond, standing } => format!(
            "You stand {} with {}.",
            standing_name(*standing),
            beyond.title()
        ),
        Event::TeachingFound { beyond } => {
            let teaching = beyond.teaching();
            let found = format!("You have found {}.", beyond.teaching_name());
            match teaching.text.trim() {
                "" => found,
                text => format!("{found} {text}"),
            }
        }
        Event::TeachingTakenUp { beyond } => {
            format!("You adhere to {} now.", beyond.teaching_name())
        }
        Event::TeachingRenounced { beyond } => {
            format!("You renounce {}.", beyond.teaching_name())
        }
        Event::ProfaneRitePerformed { rite } => match rite_named(rite) {
            Some(rite) => format!("You {}.", rite.act),
            None => "You performed a profane rite.".to_string(),
        },
        Event::ProfaneRiteSeen { by: 1 } => "Someone saw you.".to_string(),
        Event::ProfaneRiteSeen { by } => format!("You were seen. {by} people were near."),
        Event::PenanceDone { beyond, left } => {
            let more = match left {
                0 => String::new(),
                1 => " One more act is still to be atoned for.".to_string(),
                left => format!(" {left} more acts are still to be atoned for."),
            };
            format!("You do penance to {}.{more}", beyond.title())
        }
        Event::HealthRestored { person, health } => format!(
            "The night's rest restores health: {} {health}.",
            person_name(world, *person)
        ),
        Event::DeedDone {
            people,
            deed,
            worth,
        } => {
            let names: Vec<&str> = people.iter().map(|id| person_name(world, *id)).collect();
            let worth = if *worth == 1 {
                String::new()
            } else {
                format!(", counting as {worth}")
            };
            format!(
                "  A deed{worth}: {} ({}).",
                deed_text(world, deed),
                names.join(", ")
            )
        }
        Event::Studied {
            person,
            tongue,
            teacher,
            hours,
        } => {
            let person = person_name(world, *person);
            let teacher = teacher.map_or("the nedia", |id| person_name(world, id));
            format!(
                "{person} studies {} with {teacher} for {hours} hours.",
                tongue.name()
            )
        }
        Event::TextFound { text } => match text_book().text(text) {
            Some(text) => format!("You have found {}.", text.title()),
            None => "You have found a text.".to_string(),
        },
        Event::TextStudied { text } => match text_book().text(text) {
            Some(text) => format!("You study {} for {TEXT_HOURS} hours.", text.title()),
            None => "You study a text.".to_string(),
        },
        Event::ScholarTaskDone { tongue } => format!(
            "You have used {} for something that matters.",
            tongue.name()
        ),
        Event::BecameScholar { person, tongue } => format!(
            "{} is a Scholar of {} now.",
            person_name(world, *person),
            tongue.name()
        ),
        Event::TongueLearned {
            person,
            tongue,
            learned,
            risen_to,
        } => {
            let person = person_name(world, *person);
            let tongue = tongue.name();
            match risen_to {
                Some(level) => format!(
                    "  {person} reaches level {level} in {tongue}: {}.",
                    level_name(*level)
                ),
                None => format!("  {person} picks up some {tongue}, {learned} in 100."),
            }
        }
        Event::SkillRaised {
            person,
            skill,
            rank,
        } => format!(
            "{} is now at rank {rank} in {}.",
            person_name(world, *person),
            skill.name()
        ),
        Event::LevelTaken { person, level } => {
            format!("{} wakes at level {level}.", person_name(world, *person))
        }
        Event::ResilienceRestored { resilience } => {
            let parts = resilience
                .iter()
                .map(|entry| format!("{} {}", person_name(world, entry.person), entry.resilience))
                .collect::<Vec<_>>()
                .join(", ");
            format!("The night's rest restores resilience: {parts}.")
        }
        Event::WatchSet { watcher } => match watcher {
            Some(id) => format!(
                "{} will watch by the fire tonight, and won't sleep.",
                person_name(world, *id)
            ),
            None => "Nobody will keep watch tonight.".to_string(),
        },
        Event::JobSet {
            person,
            job: Some(job),
        } => format!(
            "{} {} from tonight.",
            person_name(world, *person),
            job.does()
        ),
        Event::JobSet { person, job: None } => {
            format!("{} has the evening free.", person_name(world, *person))
        }
        Event::Cooked { by } => format!(
            "{} cooks a hot meal, and everyone is the better for it.",
            person_name(world, *by)
        ),
        Event::Tended { by, person } => format!(
            "{} tends the wounds of {}.",
            person_name(world, *by),
            person_name(world, *person)
        ),
        Event::Scouted { by, skies, road } => {
            crate::evening::scout_words(person_name(world, *by), *skies, *road)
        }
        Event::GoingChosen { going } => crate::company::going_line(world, going),
        Event::LeaguestoneReached { back, .. } => {
            if back.is_zero() {
                "A leaguestone stands by the road here.".to_string()
            } else {
                format!("The party passes a leaguestone, now {back} behind.")
            }
        }
        Event::CampedAtLeaguestone => {
            "The camp lies at the foot of a leaguestone. Wraiths keep away from it.".to_string()
        }
        Event::CampWarded => {
            "The camp was not taken unawares: the party starts warded.".to_string()
        }
        Event::PackedUp { at, on_road, .. } => {
            format!(
                "The party packs up the camp {}. An hour passes.",
                camp_spot(world, *at, *on_road)
            )
        }
        Event::SleptOutside { people, night } => format!(
            "There are no beds for {people} of the company, who camp outside the town.{}",
            camp_note(night)
        ),
        Event::Slept {
            at,
            site,
            fatigue,
            copper,
            ..
        } => {
            let paid = if *copper > 0 {
                format!(" Pays {}.", coins_text(*copper))
            } else {
                String::new()
            };
            format!(
                "The party sleeps eight hours at the {} in {}.{}{}",
                site_name(world.place(*at), *site),
                world.place_name(*at),
                paid,
                fatigue_note(world, fatigue)
            )
        }
        Event::JournalWritten { .. } => "The entry is written.".to_string(),
        Event::RecruitOffered { person, .. } => format!(
            "{} is here, and could join the party.",
            person_name(world, *person)
        ),
        Event::Recruited { person, .. } => {
            let name = person_name(world, *person);
            let mut line = if world.person(*person).is_some_and(|p| p.stays_back) {
                format!("{name} joins, and stays with the company: enough go with you already.")
            } else {
                format!("{name} joins the party.")
            };
            if let Some(wage) = world.wage_of(*person) {
                line.push_str(&format!(
                    " They want {} a week, on {}.",
                    coins_text(wage),
                    crate::staying::PAYDAY
                ));
            }
            line
        }
        Event::TravelModeChanged { mode } => format!("The party travels {}.", mode.name()),
        Event::CrossingStateChanged { crossing, state } => format!(
            "{} is now {}.",
            world
                .crossing(crossing)
                .map_or(crossing.as_str(), |c| c.name.as_str()),
            state.name()
        ),
        Event::CrossingRevealed { crossing, source } => format!(
            "You learn of the crossing {crossing}{}.",
            reveal_source(world, source)
        ),
        Event::AreaRevealed {
            from,
            to,
            cells,
            source,
        } => format!(
            "The map from ({}, {}) to ({}, {}) is explored: {cells} new cells{}.",
            from.x,
            from.y,
            to.x,
            to.y,
            reveal_source(world, source)
        ),
        Event::Dismissed {
            person, at, home, ..
        } if home == at => format!(
            "{} leaves the party and stays at {}.",
            person_name(world, *person),
            world.place_name(*at)
        ),
        Event::Dismissed {
            person, at, home, ..
        } => format!(
            "{} leaves the party at {} and sets off for {}.",
            person_name(world, *person),
            world.place_name(*at),
            world.place_name(*home)
        ),
        Event::ConversationOpened { person, .. } if !world.understanding(*person).can_talk() => {
            format!("You greet {}.", person_name(world, *person))
        }
        Event::ConversationOpened {
            person, standing, ..
        } => format!(
            "You speak with {} (friendliness {}).",
            person_name(world, *person),
            standing.friendliness
        ),
        Event::FlagSet { flag } => format!("Flag set: {flag}."),
        Event::FlagCleared { flag } => format!("Flag cleared: {flag}."),
        Event::ItemGiven {
            person,
            item,
            count,
        } => format!("{} gives you {count} {item}.", person_name(world, *person)),
        Event::ItemTaken {
            person,
            item,
            count,
        } => format!("You give {} {count} {item}.", person_name(world, *person)),
        Event::CoinsPaid { person, copper } => {
            format!(
                "You pay {} {}.",
                person_name(world, *person),
                coins_text(*copper)
            )
        }
        Event::ItemGranted { item, count } => format!("You receive {count} {item}."),
        Event::LitanyTaught { person } => format!(
            "{} teaches you the litany: “{}”",
            person_name(world, *person),
            crate::rites::litany().litany
        ),
        Event::CombatStarted { person } => format!("{} attacks.", person_name(world, *person)),
        Event::FightBegan { cause, .. } => match cause {
            FightCause::TooHostileToTalk { person }
            | FightCause::Dialogue { person }
            | FightCause::Robbers { person }
            | FightCause::PlayerAttack { person } => {
                let begins = format!("A fight with {} begins.", person_name(world, *person));
                match world.kill_warning() {
                    Some(warning) => format!("{begins} {warning}"),
                    None => begins,
                }
            }
            FightCause::Hunt { mob } => format!("The party closes on the {}.", mob.name()),
            FightCause::Encounter { mob } => format!("The {} come at the party.", mob.name()),
            FightCause::Haunt { mob } => {
                format!(
                    "The {} that haunts you comes back in the night.",
                    mob.name()
                )
            }
        },
        Event::FightRound {
            round,
            events,
            reasons,
        } => {
            let (mut hits, mut misses, mut downed, mut yielded) = (0, 0, 0, 0);
            let running = reasons.values().filter(|r| **r == ReasonTag::Flee).count();
            for event in events {
                match event {
                    CombatEvent::AttackResolved { hit: true, .. } => hits += 1,
                    CombatEvent::AttackResolved { hit: false, .. }
                    | CombatEvent::StrikeWhiffed { .. } => misses += 1,
                    CombatEvent::Downed { .. } => downed += 1,
                    CombatEvent::Yielded { .. } => yielded += 1,
                    _ => {}
                }
            }
            let mut line = format!("Round {round}: {hits} hits, {misses} misses, {downed} down.");
            if running > 0 {
                line.push_str(&format!(" {running} running for it."));
            }
            if yielded > 0 {
                line.push_str(&format!(" {yielded} gave up."));
            }
            line
        }
        Event::FightEnded { outcome, .. } => match outcome {
            FightOutcome::Won(side) if *side == Side::PARTY => {
                "The party wins the fight.".to_string()
            }
            FightOutcome::Won(_) => "The party loses the fight.".to_string(),
            FightOutcome::NobodyStanding => "Nobody is left standing.".to_string(),
        },
        Event::RecruitableChanged {
            person,
            recruitable,
        } => {
            if *recruitable {
                format!("{} could now join the party.", person_name(world, *person))
            } else {
                format!("{} will not join the party.", person_name(world, *person))
            }
        }
        Event::Said {
            person,
            text,
            reply,
        } => {
            if reply.trim().is_empty() {
                format!(
                    "You: \"{text}\"
{} says nothing.",
                    person_name(world, *person)
                )
            } else {
                format!(
                    "You: \"{text}\"
{}: \"{reply}\"",
                    person_name(world, *person)
                )
            }
        }
        Event::ConversationEnded { person } => {
            format!("You leave {}.", person_name(world, *person))
        }
        Event::TooHostileToTalk {
            person,
            friendliness,
        } => format!(
            "{} is too hostile to talk to (friendliness {friendliness}). A fight begins.",
            person_name(world, *person)
        ),
        Event::HostilityChanged {
            from,
            toward,
            index,
        } => format!(
            "The {}'s hostility toward {} is now {index}.",
            world.faction_name(from),
            world.faction_name(toward)
        ),
        Event::FactionHeadChanged { faction, head } => match head {
            Some(person) => format!(
                "{} now leads the {}.",
                person_name(world, *person),
                world.faction_name(faction)
            ),
            None => format!("The {} no longer has a head.", world.faction_name(faction)),
        },
        Event::RoleAssigned {
            faction,
            role,
            person,
        } => format!(
            "{} is now {} of the {}.",
            person_name(world, *person),
            role_name(world, faction, role),
            world.faction_name(faction)
        ),
        Event::RoleRemoved {
            faction,
            role,
            person,
        } => format!(
            "{} is no longer {} of the {}.",
            person_name(world, *person),
            role_name(world, faction, role),
            world.faction_name(faction)
        ),
        Event::FactionActiveChanged { faction, active } => {
            if *active {
                format!("The {} comes into play.", world.faction_name(faction))
            } else {
                format!("The {} fades from play.", world.faction_name(faction))
            }
        }
        Event::CrimeRecorded {
            faction,
            victim: Some(victim),
            kind,
            ..
        } if kind == LOST_COMPANION => format!(
            "The {} holds the death of {} against you.",
            world.faction_name(faction),
            person_name(world, *victim)
        ),
        Event::CrimeRecorded {
            faction,
            offender,
            kind,
            weight,
            ..
        } => format!(
            "The {} records a crime of {kind} by {} (weight {weight}).",
            world.faction_name(faction),
            person_name(world, *offender)
        ),
        Event::QuestStarted { quest, .. } => {
            format!("New quest: {}.", quest_name(world, quest))
        }
        Event::QuestStageChanged { quest, to, .. } => {
            let text = world
                .quest(quest)
                .and_then(|q| q.stage(to))
                .map(|s| s.objective.trim())
                .unwrap_or("");
            if text.is_empty() {
                format!("{}: the quest moves on.", quest_name(world, quest))
            } else {
                format!("{}: {text}", quest_name(world, quest))
            }
        }
        Event::ObjectiveDone {
            quest, objective, ..
        } => {
            let text = world
                .quest(quest)
                .and_then(|q| {
                    q.stages
                        .iter()
                        .flat_map(|s| &s.objectives)
                        .find(|o| &o.key == objective)
                })
                .map_or(objective.as_str(), |o| o.text.as_str());
            format!("{}: done, {text}.", quest_name(world, quest))
        }
        Event::QuestEnded { quest, outcome, .. } => {
            format!("Quest {}: {}.", outcome.name(), quest_name(world, quest))
        }
        Event::QuestRevealed { quest } => {
            format!("New quest: {}.", quest_name(world, quest))
        }
        Event::QuestSignal { .. } | Event::TopicAdded { .. } | Event::TopicRemoved { .. } => {
            String::new()
        }
        Event::QuestLoopStopped => {
            "The quests kept setting each other off, so the check stopped.".to_string()
        }
        Event::JoinedFaction { faction, role } => match role {
            Some(role) => format!(
                "You join the {} as {}.",
                world.faction_name(faction),
                role_name(world, faction, role)
            ),
            None => format!("You join the {}.", world.faction_name(faction)),
        },
        Event::LeftFaction { faction } => {
            format!("You leave the {}.", world.faction_name(faction))
        }
        Event::FactionFormed { faction } => {
            format!("You found the {}.", world.faction_name(faction))
        }
        Event::FatesDue { fighters } => format!(
            "The fight is won. {} fallen wait for your choice: fate kill, rob, capture or leave.",
            fighters.len()
        ),
        Event::AnimalBought { name, mob, owner } => format!(
            "The {} is called {name}, and is {}'s.",
            mob.name().to_lowercase(),
            person_name(world, *owner)
        ),
        Event::TurnedLoose { name, mob } => {
            format!(
                "The party lets {name} the {} go.",
                mob.name().to_lowercase()
            )
        }
        Event::PulleyPaid { copper } => format!(
            "The party's goods ride the pulley, for {}.",
            coins_text(*copper)
        ),
        Event::WagonLeft { on_the_road: false } => "The wagon is left standing here.".to_string(),
        Event::WagonLeft { on_the_road: true } => format!(
            "The wagon is left standing on the road. It will be there for {} days.",
            crate::WAGON_STANDS_MINUTES / (24 * 60)
        ),
        Event::WagonLost => {
            "  The wagon left on the road is gone, and all that was in it.".to_string()
        }
        Event::CaravanJoined { to, paid, guard } => {
            let place = world.place_name(*to);
            match guard {
                true => format!("The party will guard the caravan to {place}. It is ready to go."),
                false => format!(
                    "The party pays {} to ride with the caravan to {place}. It is ready to go.",
                    coins_text(*paid)
                ),
            }
        }
        Event::CaravanLeft { to, why } => {
            let place = world.place_name(*to);
            match why {
                crate::RideOver::Arrived => format!("The caravan ends its road at {place}."),
                crate::RideOver::Left => format!("The party leaves the caravan to {place}."),
                crate::RideOver::WentOn => {
                    format!("The caravan to {place} has gone on without the party.")
                }
            }
        }
        Event::CaravanDefended { mob, count } => format!(
            "  The caravan's guards drive off {}.",
            match count {
                1 => format!("the {}", mob.name()),
                _ => format!("{count} {}", mob.name()),
            }
        ),
        Event::WaresShown { person } => {
            format!("{} shows you what they have.", person_name(world, *person))
        }
        Event::StallShut { person, why } => {
            format!("{} is not trading: {why}.", person_name(world, *person))
        }
        Event::Traded {
            person,
            bought,
            sold,
            paid,
            earned,
        } => {
            let goods = |side: &[(String, u32)]| -> String {
                let lines: Vec<String> = side
                    .iter()
                    .map(|(key, count)| {
                        // One animal of the party's own goes by its name.
                        if let Some((_, name)) = key.split_once('/') {
                            return name.to_string();
                        }
                        let label = crate::trade_book()
                            .good(key)
                            .map_or(key.as_str(), |good| good.label.as_str());
                        format!("{} ×{count}", label.to_lowercase())
                    })
                    .collect();
                lines.join(", ")
            };
            let who = person_name(world, *person);
            let deal = match (bought.is_empty(), sold.is_empty()) {
                (false, true) => format!("You buy from {who}: {}.", goods(bought)),
                (true, _) => format!("You sell to {who}: {}.", goods(sold)),
                (false, false) => format!(
                    "You trade with {who}: {} for {}.",
                    goods(sold),
                    goods(bought)
                ),
            };
            let coins = match (paid, earned) {
                (0, 0) => "No coins change hands.".to_string(),
                (0, earned) => format!("You are paid {}.", coins_text(*earned)),
                (paid, _) => format!("You pay {}.", coins_text(*paid)),
            };
            format!("{deal} {coins}")
        }
        Event::Robbed {
            person,
            copper,
            goods,
            horses,
            ..
        } => {
            let mut lost = vec![coins_text(*copper)];
            lost.extend(goods.iter().map(|(name, count)| format!("{name} ×{count}")));
            lost.extend(horses.iter().map(|name| format!("the horse {name}")));
            let lost = lost.join(", ");
            format!("{} is robbed of {lost}.", person_name(world, *person))
        }
        Event::Captured { person, .. } => {
            format!("{} is taken captive.", person_name(world, *person))
        }
        Event::Held { by, .. } => match by {
            Some(by) => format!("{} holds you captive.", person_name(world, *by)),
            None => "You are held captive.".to_string(),
        },
        Event::RansomSent { to, copper, time } => format!(
            "Word goes to {} for {}. It will be {time} there and back.",
            world.lender_name(to),
            coins_text(*copper)
        ),
        Event::EscapeFailed { person } => format!(
            "{} tries to get away, and is caught and hurt.",
            person_name(world, *person)
        ),
        Event::Freed { how } => world.freed_line(how),
        Event::StoppedByGuards { by, .. } => {
            format!("{} stops you at the gate.", person_name(world, *by))
        }
        Event::StoppedByRobbers { by, count, .. } => {
            let by = person_name(world, *by);
            match count {
                0 | 1 => format!("{by}, a robber, stops you on the road."),
                _ => format!("{by} and {} other robbers stop you on the road.", count - 1),
            }
        }
        Event::Dead { person, deed } => crate::burial::deed_line(world, *person, *deed),
        // PLACEHOLDER words.
        Event::Sold { person, to, copper } => format!(
            "{} gives you {} and leads {} away.",
            person_name(world, *to),
            coins_text(*copper),
            person_name(world, *person)
        ),
        Event::BoughtBack {
            person,
            from,
            copper,
        } => format!(
            "You give {} {}. {} walks free, and does not thank you.",
            person_name(world, *from),
            coins_text(*copper),
            person_name(world, *person)
        ),
        Event::Forgot { person } => format!(
            "{} wakes and looks round the camp as if for the first time.",
            person_name(world, *person)
        ),
        Event::WentOnAlone { person } => {
            format!("{} has gone on alone.", person_name(world, *person))
        }
        Event::DoneAtNight { says } => says.clone(),
        Event::WalkedOut { person, cause } => format!(
            "{} is gone in the morning. {}",
            person_name(world, *person),
            match cause {
                None => "They would not walk with someone who sells people.",
                Some(cause) => cause.gone_words(),
            }
        ),
        Event::AsksToSpeak { person, back, .. } => {
            let name = person_name(world, *person);
            if *back {
                format!("{name} has found you again, and wants a word.")
            } else {
                format!("{name} asks to speak with you.")
            }
        }
        Event::CompanionAnswered { person, answer } => {
            let name = person_name(world, *person);
            match answer {
                Answer::Promise => format!("{name} will hold you to that."),
                Answer::Explain => format!("{name} hears you out, and stays for now."),
                Answer::Pay => format!("{name} is paid, and stays."),
                Answer::LetGo => format!("{name} thanks you, and goes."),
                Answer::TakeBack => format!("{name} is with you again."),
                Answer::TurnAway => format!("{name} goes back the way they came."),
            }
        }
        Event::WagesPaid { people, copper } => {
            let whom = match people {
                1 => "one of the company".to_string(),
                many => format!("{many} of the company"),
            };
            format!("Payday. {} to {whom}.", coins_text(*copper))
        }
        Event::WagesMissed { people, copper } => {
            let whom = match people {
                1 => "One of the company is".to_string(),
                many => format!("{many} of the company are"),
            };
            format!(
                "Payday, and no coin for it. {whom} owed {}.",
                coins_text(*copper)
            )
        }
        Event::CampLeft { people, minder } => match (people, minder) {
            (0, _) | (_, None) => "You leave the camp standing, with nobody in it.".to_string(),
            (_, Some(minder)) => format!(
                "You leave the camp standing. {} minds it.",
                person_name(world, *minder)
            ),
        },
        Event::CampJoined { pitched, .. } => {
            if *pitched {
                "You are back in your camp.".to_string()
            } else {
                "Your company is with you again.".to_string()
            }
        }
        Event::CampSentFor { to, time } => format!(
            "Word goes to the camp. They will be at {} in {time}.",
            world.place_name(*to)
        ),
        Event::CampArrived { at } => {
            format!("Your company has come to {}.", world.place_name(*at))
        }
        Event::Hired {
            captain,
            hands,
            fighters,
        } => format!(
            "{} will answer to {}.",
            crate::bands::hired_words(*hands, *fighters),
            person_name(world, *captain)
        ),
        Event::BandLetGo { captain, people } => match people {
            1 => format!(
                "You let the one hired under {} go.",
                person_name(world, *captain)
            ),
            many => format!(
                "You let the {many} hired under {} go.",
                person_name(world, *captain)
            ),
        },
        Event::BandHandedOver { to, people } => match people {
            1 => format!(
                "The one who was hired answers to {} now.",
                person_name(world, *to)
            ),
            many => format!(
                "The {many} who were hired answer to {} now.",
                person_name(world, *to)
            ),
        },
        Event::BandLeaves(news) => news.line(world),
        Event::PutInCharge { person } => {
            format!("{} will mind the camp.", person_name(world, *person))
        }
        Event::WarnedAtCamp { person, .. } => format!(
            "{} has had enough, and has said so. They stay for now.",
            person_name(world, *person)
        ),
        Event::QuestReopened { quest, known } => match world.quest(quest).filter(|_| *known) {
            Some(quest) => format!("{} goes on.", quest.name),
            None => String::new(),
        },
        Event::CaptiveGone { person, how } => crate::captives::gone_line(world, *person, *how),
        Event::RobbersPaid { by, copper } => format!(
            "You pay {} {}, and they let you by.",
            person_name(world, *by),
            coins_text(*copper)
        ),
        Event::BloodPricePaid { copper } => {
            format!("You pay the blood price: {}.", coins_text(*copper))
        }
        Event::Spared { person, .. } => {
            format!("{} is left to get up.", person_name(world, *person))
        }
        Event::WoundTaken { person, severity } => format!(
            "{} has a {} wound.",
            person_name(world, *person),
            severity.name()
        ),
        Event::WoundHealed { person, severity } => format!(
            "{}'s {} wound has healed.",
            person_name(world, *person),
            severity.name()
        ),
        Event::Killed { person, by } => match by {
            Some(by) => format!(
                "{} kills {}.",
                person_name(world, *by),
                person_name(world, *person)
            ),
            None => format!("{} dies.", person_name(world, *person)),
        },
        Event::Attacked { person, by } => match by {
            Some(by) => format!(
                "{} attacks {}.",
                person_name(world, *by),
                person_name(world, *person)
            ),
            None => format!("{} is attacked.", person_name(world, *person)),
        },
        Event::CrimeResolved { id, status } => {
            format!("Crime record {} is {}.", id.0, status.name())
        }
        Event::AttitudeChanged { person, index } => format!(
            "{}'s attitude toward the player is now {index}.",
            person_name(world, *person)
        ),
        Event::Equipped { person, item, slot } => format!(
            "{} equips the {item} on the {slot}.",
            person_name(world, *person)
        ),
        Event::Unequipped { person, item, slot } => format!(
            "{} takes the {item} off the {slot} and puts it back in the pack.",
            person_name(world, *person)
        ),
        Event::Dropped {
            item,
            count,
            in_wagon: true,
        } => format!("The party leaves {item} ×{count} in the wagon."),
        Event::Dropped { item, count: 1, .. } => format!("The party leaves the {item} behind."),
        Event::Dropped { item, count, .. } => format!("The party leaves {item} ×{count} behind."),
        Event::Used { person, item } => {
            format!("{} uses the {item}.", person_name(world, *person))
        }
        Event::EffectFired {
            person,
            item,
            kind,
            payload,
        } => format!(
            "{}'s {item}, {}, {}.",
            person_name(world, *person),
            kind.name(),
            payload.note()
        ),
        Event::PlaceAdded {
            place,
            from,
            length,
            ..
        } => {
            let key = world.place(*place).map_or("?", |p| p.key.as_str());
            format!(
                "{} [{}] is added to the map, {} from {}.",
                world.place_name(*place),
                key,
                length,
                world.place_name(*from)
            )
        }
        Event::ScheduleChanged { person } => {
            format!("{} keeps a new schedule.", person_name(world, *person))
        }
        Event::Waited { hours, .. } => format!("The party waits {hours} hours."),
        Event::Stepped { .. } => "An hour passes.".to_string(),
        Event::TimeModeChanged { mode } => format!("The clock is now {mode}."),
        Event::TimeScaleChanged { scale } => format!("The clock runs at {scale}× real time."),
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
        } => {
            let (a, t) = (name(*attacker), name(*target));
            match (*hit, struck) {
                (false, _) => format!("{a} misses {t}."),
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
        CombatEvent::Downed { actor } => format!("{} is down.", name(*actor)),
        CombatEvent::Fled { actor } => format!("{} runs from the fight.", name(*actor)),
        CombatEvent::Yielded { actor } => format!("{} gives up.", name(*actor)),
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
