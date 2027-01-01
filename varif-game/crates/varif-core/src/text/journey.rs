//! The event lines for the journey: the road, growth and camp.

use super::*;
use crate::gather::Supply;

/// The line for setting out, the road, encounters, haunts, walking and camping.
pub(super) fn road_line(world: &World, event: &Event) -> String {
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
        Event::Gathered {
            supply,
            what,
            count,
        } => format!("You gather {} of {what}.", supply.counted(*count)),
        Event::LeaguestoneRead { stone, readings } => {
            crate::leaguestones::reading_words(world, stone, readings)
        }
        Event::FlasksFilled { count, rain } => {
            let flasks = Supply::Water.counted(*count);
            let how = if *rain { "with rain" } else { "with water" };
            format!("You fill {flasks} {how}.")
        }
        Event::Harvested {
            mob, count, left, ..
        } => {
            let rations = Supply::Food.counted(*count);
            let rest = match left {
                0 => String::new(),
                left => format!(" There is enough left for {left} more."),
            };
            format!(
                "You cut {rations} from the {}.{rest}",
                mob.name().to_lowercase()
            )
        }
        Event::AteFromHand { mob, .. } => format!(
            "The {} eats from your hand and stays by you.",
            mob.name().to_lowercase()
        ),
        Event::Tamed { mob, name } => {
            let kind = mob.name().to_lowercase();
            let rides = match crate::mob::is_ridden(mob) {
                true => " It will carry a rider.",
                false => "",
            };
            format!("The {kind} follows you now. You call it {name}.{rides}")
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
        _ => unreachable!("road_line is only called for its own events"),
    }
}

/// The line for tales, acts, favour, teachings, study and skills.
pub(super) fn growth_line(world: &World, event: &Event) -> String {
    match event {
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
        _ => unreachable!("growth_line is only called for its own events"),
    }
}

/// The line for watches, camp jobs, sleep, recruits, crossings and dismissals.
pub(super) fn camp_line(world: &World, event: &Event) -> String {
    match event {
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
        Event::SentOut { people, task } => {
            let goes = if people.len() == 1 { "goes" } else { "go" };
            format!(
                "{} {goes} out to {}. They will be gone half an hour or more.",
                world.names_text(people),
                task.verb()
            )
        }
        Event::WaitedFor { people, minutes } => {
            let s = if *minutes == 1 { "" } else { "s" };
            let names = world.names_text(people);
            format!("The party waits {minutes} minute{s} for {names}.")
        }
        Event::CameBack {
            people,
            task,
            brought,
            seen,
        } => crate::errands::back_words(world, people, *task, brought, seen),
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
        Event::PlaceMarked { name, source, .. } => format!(
            "{name} is marked on your map{}.",
            reveal_source(world, source)
        ),
        Event::MarkRemoved { name, .. } => format!("{name} is rubbed off your map."),
        Event::CrossedCountry { time, .. } => {
            format!("The party crosses open country for {time}.")
        }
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
        _ => unreachable!("camp_line is only called for its own events"),
    }
}
