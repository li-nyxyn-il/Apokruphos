//! The play commands: travel, the clock, the sheet, the map, people and fights.

use super::*;
use varif_core::{PageAct, TextId};

mod gear;
mod mind;
mod places;
pub(crate) use gear::*;
pub(crate) use mind::*;
pub(crate) use places::*;

/// A question the program is waiting for the player to answer.
pub(super) enum Asking {
    Nothing,
    /// These people could join the party; the first is asked about now.
    Recruit(Vec<PersonId>),
    /// Several ways lead to the place; the player picks one by number.
    /// `hours` is how long the first order on that way lasts.
    WhichWay {
        routes: Vec<Itinerary>,
        hours: u32,
    },
    /// Walk to the first of these stops? The rest follow, one question each.
    NextStop {
        stops: Vec<PlaceId>,
        first_leg: bool,
        hours: u32,
    },
}

/// Sends one command to the world and prints what happened. True if the
/// world accepted it.
pub(super) fn run(world: &mut World, command: Command) -> bool {
    match world.apply(command) {
        Ok(events) => {
            for (i, event) in events.iter().enumerate() {
                if event.unseen() || said_nothing_before_leaving(&events, i) {
                    continue;
                }
                println!("{}", event_line(world, event));
                if let Event::WaresShown { person } = event {
                    show_wares(world, *person);
                }
            }
            true
        }
        Err(error) => {
            println!("Refused: {error}.");
            false
        }
    }
}

/// Handles "go <hours> <place>". Walks straight there when a road joins the
/// two places; otherwise searches for the ways that lead there and asks.
pub(super) fn go(world: &mut World, rest: &str) -> Asking {
    let Some((hours_text, place_text)) = rest.split_once(char::is_whitespace) else {
        println!("Say how many hours: go <hours> <place>.");
        return Asking::Nothing;
    };
    let Ok(hours) = hours_text.parse::<u32>() else {
        println!("Say how many hours: go <hours> <place>.");
        return Asking::Nothing;
    };
    if hours == 0 {
        println!("Travel at least one hour.");
        return Asking::Nothing;
    }
    let Some(to) = world.find_place(place_text) else {
        println!("There is no place called \"{place_text}\".");
        return Asking::Nothing;
    };
    let here = world.party_at;
    if to == here || world.road_between(here, to).is_some() {
        run(
            world,
            Command::Travel {
                to,
                time: GameMinutes::from_hours(hours),
            },
        );
        return Asking::Nothing;
    }

    let (from_name, to_name) = (world.place_name(here), world.place_name(to));
    let mut routes = world.routes_between(here, to);
    let hidden = routes.len().saturating_sub(MAX_WAYS);
    routes.truncate(MAX_WAYS);
    match routes.len() {
        0 => {
            println!("No road leads from {from_name} to {to_name}, by any way.");
            Asking::Nothing
        }
        1 => {
            let route = routes.remove(0);
            println!(
                "No road runs straight from {from_name} to {to_name}. The way goes through {} ({}).",
                through(world, &route.stops),
                length(&route)
            );
            Asking::NextStop {
                stops: route.stops,
                first_leg: true,
                hours,
            }
        }
        n => {
            if hidden == 0 {
                println!(
                    "No road runs straight from {from_name} to {to_name}. There are {n} ways:"
                );
            } else {
                println!(
                    "No road runs straight from {from_name} to {to_name}. The {n} quickest ways:"
                );
            }
            for (i, route) in routes.iter().enumerate() {
                println!(
                    "  {}. through {}: {}",
                    i + 1,
                    through(world, &route.stops),
                    length(route)
                );
            }
            if hidden > 0 {
                println!("  ({hidden} slower ways are not shown.)");
            }
            Asking::WhichWay { routes, hours }
        }
    }
}

/// Starts the first leg of a route with an order of `hours`. Returns the
/// stops still to come, or nothing if the world refused the leg.
pub(super) fn set_out(world: &mut World, stops: Vec<PlaceId>, hours: u32) -> Vec<PlaceId> {
    let Some((&first, rest)) = stops.split_first() else {
        return Vec::new();
    };
    let time = GameMinutes::from_hours(hours);
    if run(world, Command::Travel { to: first, time }) {
        rest.to_vec()
    } else {
        Vec::new()
    }
}

pub(super) fn stay(world: &World) {
    println!("The party stays at {}.", world.place_name(world.party_at));
}

/// The places a route passes on the way, without its destination.
pub(super) fn through(world: &World, stops: &[PlaceId]) -> String {
    let passed = &stops[..stops.len().saturating_sub(1)];
    passed
        .iter()
        .map(|&id| world.place_name(id))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn length(route: &Itinerary) -> String {
    format!("{}, {}", route.length, route.time)
}

/// Real time the host has measured and not yet handed to the world clock.
pub(super) struct HostClock {
    pub(super) last: Instant,
    pub(super) carry_ms: u128,
}

/// Passes the real time this process has seen since the last call, through
/// the same pump as the game: the world's time scale turns it into whole
/// game seconds, so a walk moves as it does in the game. The core does not
/// read the operating system clock. In turn-based mode, and while the clock
/// is paused, the gap is dropped.
pub(super) fn pass_elapsed(world: &mut World, clock: &mut HostClock) {
    let elapsed = clock.last.elapsed();
    clock.last = Instant::now();
    let seconds = pump::elapsed_game_seconds(world, &mut clock.carry_ms, elapsed.as_secs_f32());
    if seconds == 0 {
        return;
    }
    let moved = world.advance_seconds(seconds);
    for event in moved.events.iter().filter(|e| !e.unseen()) {
        println!("{}", event_line(world, event));
    }
}

pub(super) fn is_clock_command(answer: &str) -> bool {
    matches!(
        answer.split_whitespace().next(),
        Some("wait" | "step" | "mode" | "time" | "scale")
    )
}

pub(super) fn wait(world: &mut World, rest: &str) {
    match rest.parse::<u32>() {
        Ok(hours) => {
            run(world, Command::Wait { hours });
        }
        Err(_) => println!("Wait from {MIN_WAIT_HOURS} to {MAX_WAIT_HOURS} hours: wait <hours>."),
    }
}

pub(super) fn set_mode(world: &mut World, rest: &str) {
    let mode = match rest {
        "real" | "realtime" | "real-time" => TimeMode::RealTime,
        "turn" | "turns" | "turn-based" | "turnbased" => TimeMode::TurnBased,
        "" => {
            println!("{}", clock_line(world));
            return;
        }
        _ => {
            println!("Use: mode real, or mode turn.");
            return;
        }
    };
    run(world, Command::SetTimeMode { mode });
}

/// Handles "travel" and "travel <foot|horse|caravan>".
pub(super) fn set_travel_mode(world: &mut World, rest: &str) {
    let mode = match rest.trim().to_lowercase().as_str() {
        "" => {
            println!("The party travels {}.", world.travel_mode.name());
            return;
        }
        "foot" | "walk" | "on foot" => TravelMode::OnFoot,
        "horse" | "horseback" | "ride" => TravelMode::Horse,
        "caravan" | "wagon" => TravelMode::Caravan,
        other => {
            println!("No travel mode \"{other}\". Use foot, horse or caravan.");
            return;
        }
    };
    run(world, Command::SetTravelMode { mode });
}

pub(super) fn set_scale(world: &mut World, clock: &mut HostClock, rest: &str) {
    if rest.is_empty() {
        println!("{}", clock_line(world));
        return;
    }
    let Ok(scale) = rest.parse::<u32>() else {
        println!("The time scale is a number from {MIN_TIME_SCALE} to {MAX_TIME_SCALE}.");
        return;
    };
    if run(world, Command::SetTimeScale { scale }) {
        clock.carry_ms = 0;
    }
}

pub(super) fn clock_line(world: &World) -> String {
    let paused = if world.clock_paused { ", paused" } else { "" };
    format!(
        "{}, {:02}:{:02} ({}, {}×){paused}",
        world.date, world.hour, world.minute, world.time_mode, world.time_scale
    )
}

pub(super) fn look(world: &World) {
    let here = world.party_at;
    let Some(place) = world.place(here) else {
        println!("The party is nowhere.");
        return;
    };

    println!("{}", clock_line(world));
    println!("{} ({:?})", place.name, place.kind);
    if let Some(temple) = &place.temple {
        let state = if temple.ruined { ", in ruins" } else { "" };
        println!("  Krypt of {}{}", temple.krypt_of, state);
        if let Some(rite) = &temple.rite {
            println!("  Rite: {rite}");
        }
        if !temple.nedia.is_empty() {
            println!("  Nedia of {}", temple.nedia.join(", "));
        }
        if !temple.tongues.is_empty() && !temple.ruined {
            let tongues: Vec<&str> = temple.tongues.iter().map(|t| t.name()).collect();
            println!("  The nedia teaches {}", tongues.join(", "));
        }
    }
    if let Some(site) = world.party_site {
        println!(
            "  The party stands at the {}.",
            site_name(Some(place), site)
        );
        println!("  Type walk to see where it can go in {}.", place.name);
    }
    // In a city, only the people at the site the party stands at are here.
    for person in world.residents(here).filter(|person| {
        place.sites.is_empty()
            || world.current_site_of(person).and_then(|(_, site)| site) == world.party_site
    }) {
        println!("  {} ({}) is here.", person.name, person.title);
    }
    if !world.nearby_npcs().is_empty() {
        println!("  Type nearby to see who you can interact with.");
    }
    if world.camped {
        println!("  The party is camped.");
    }

    println!("Roads:");
    for (to, road) in world.neighbours(here) {
        let key = world.place(to).map_or("?", |p| p.key.as_str());
        println!("  {} [{}], {}", world.place_name(to), key, road.length);
    }
}

pub(super) fn sky(world: &World) {
    let majors: Vec<&str> = world.sky.majors().iter().map(|a| a.name()).collect();
    let minors: Vec<&str> = world.sky.minors().iter().map(|m| m.name()).collect();
    println!("Tonight the Akstada are {}.", majors.join(", "));
    println!("Among the lesser stars: {}.", minors.join(", "));
}

pub(super) fn journal(world: &World) {
    if world.journal.is_empty() {
        println!("The journal is empty.");
    }
    for entry in &world.journal {
        println!("{}, at {}", entry.date, world.place_name(entry.at));
        println!("  {}", entry.text);
    }
}

/// Handles "interact <npc>": finds them among the nearby NPCs by number, key
/// or name, and opens the conversation.
pub(super) fn interact(world: &mut World, rest: &str) {
    let people = world.nearby_npcs();
    if rest.is_empty() {
        println!("Interact with whom? Type nearby for the list.");
        return;
    }
    let wanted = rest.to_lowercase();
    let found = match wanted.parse::<usize>() {
        Ok(n) if (1..=people.len()).contains(&n) => Some(people[n - 1]),
        _ => people.iter().copied().find(|&id| {
            world
                .person(id)
                .is_some_and(|p| p.key.to_lowercase() == wanted || p.name.to_lowercase() == wanted)
        }),
    };
    let Some(person) = found else {
        println!("No one called \"{rest}\" is nearby.");
        return;
    };
    if run(world, Command::Interact { person }) && world.conversation == Some(person) {
        show_options(world, person);
    }
}

/// Attacks a nearby NPC, found as [`interact`] finds one.
pub(super) fn attack(world: &mut World, rest: &str) {
    let people = world.nearby_npcs();
    let wanted = rest.to_lowercase();
    let found = match wanted.parse::<usize>() {
        Ok(n) if (1..=people.len()).contains(&n) => Some(people[n - 1]),
        _ => people.iter().copied().find(|&id| {
            world
                .person(id)
                .is_some_and(|p| p.key.to_lowercase() == wanted || p.name.to_lowercase() == wanted)
        }),
    };
    match found {
        Some(person) => {
            run(world, Command::BeginFight { person });
        }
        None if rest.is_empty() => println!("Attack whom? Type nearby for the list."),
        None => println!("No one called \"{rest}\" is nearby."),
    }
}

/// Chooses what happens to the next fallen foe once the party has won.
pub(super) fn fate(world: &mut World, rest: &str) {
    let Some(fighter) = world
        .fight
        .as_ref()
        .and_then(|a| a.fates_due.iter().next().copied())
    else {
        println!("No fallen foe waits for a fate.");
        return;
    };
    let wanted = rest.to_lowercase();
    match Fate::CHOOSABLE
        .into_iter()
        .find(|f| f.name().to_lowercase() == wanted)
    {
        Some(fate) => {
            run(world, Command::ChooseFate { fighter, fate });
        }
        None => println!("Choose kill, rob, capture or leave."),
    }
}

/// The rites the party could speak in camp over what haunts the player, with
/// their odds, or speaks the one with the number given.
pub(super) fn rite(world: &mut World, rest: &str) {
    let rites = world.camp_rites();
    if rites.is_empty() {
        let player = world.player_id();
        let why = match (world.haunts.first(), player) {
            (None, _) | (_, None) => "Nothing haunts you.".to_string(),
            // What stops the player says most: no camp, no litany, a daemon,
            // or a rite already spoken tonight.
            (Some(haunt), Some(player)) => match world.camp_rite(player, haunt.spirit) {
                Err(why) => format!("No rite can be spoken: {why}."),
                Ok(_) => "No rite can be spoken.".to_string(),
            },
        };
        println!("{why}");
        return;
    }
    if rest.is_empty() {
        for (n, rite) in rites.iter().enumerate() {
            let speaker = world.person(rite.speaker).map_or("?", |p| p.name.as_str());
            println!(
                "{}. {speaker}, over the {}: {}",
                n + 1,
                rite.mob.name(),
                rite.odds
            );
        }
        println!("Type rite and a number to speak one. A mistake wakes the spirit.");
        return;
    }
    let picked = rest
        .parse::<usize>()
        .ok()
        .and_then(|n| rites.get(n.checked_sub(1)?));
    match picked {
        Some(rite) => {
            run(
                world,
                Command::SpeakRite {
                    speaker: rite.speaker,
                    spirit: rite.spirit,
                },
            );
        }
        None => println!("Choose a number from 1 to {}.", rites.len()),
    }
}

/// Shows who keeps the night watch, or sets them by the start of their name.
pub(super) fn watch(world: &mut World, rest: &str) {
    let name = |id: PersonId| world.person(id).map_or("?", |p| p.name.as_str());
    if rest.is_empty() {
        match world.watching() {
            Some(id) => println!("{} keeps the watch.", name(id)),
            None => println!("Nobody keeps the watch."),
        }
        return;
    }
    let wanted = rest.to_lowercase();
    let watcher = if ["nobody", "none"].contains(&wanted.as_str()) {
        None
    } else {
        let found = world
            .party_ids()
            .into_iter()
            .find(|&id| name(id).to_lowercase().starts_with(&wanted));
        if found.is_none() {
            println!("Nobody in the party has a name starting with \"{rest}\".");
            return;
        }
        found
    };
    run(world, Command::SetWatch { watcher });
}

/// Shows how the camp could be left standing, or how the one that stands does
/// without the player, or takes the choice numbered `rest`.
pub(super) fn standing_camp(world: &mut World, rest: &str) {
    let page = world.camp_page();
    page_of_people(world, "camped", page, "No camp to leave standing.", rest);
}

/// Shows how the evening in camp is spent and who does its work, or makes the
/// change with that number.
pub(super) fn evening(world: &mut World, rest: &str) {
    let page = world.evening_page();
    page_of_people(world, "evening", page, "No camp to spend it in.", rest);
}

/// Shows the company and who of it goes with the player, or changes the one
/// with that number.
pub(super) fn company(world: &mut World, rest: &str) {
    let page = world.company_page();
    page_of_people(world, "company", page, "Nobody follows you.", rest);
}

/// Shows the party's captives and what can be done with each, or does the
/// one with that number.
pub(super) fn captives(world: &mut World, rest: &str) {
    let page = world.captives_page();
    page_of_people(world, "captives", page, "You have no captives.", rest);
}

/// The same for the dead near the party.
pub(super) fn dead(world: &mut World, rest: &str) {
    let page = world.dead_page();
    page_of_people(world, "dead", page, "Nobody lies dead here.", rest);
}

fn page_of_people(
    world: &mut World,
    word: &str,
    page: Option<varif_core::CaptivePage>,
    none: &str,
    rest: &str,
) {
    let Some(page) = page else {
        println!("{none}");
        return;
    };
    let number = rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    if let Some(option) = number.and_then(|n| page.choices.get(n)) {
        if run(world, option.command.clone()) {
            if let Some(person) = world.conversation {
                show_options(world, person);
            }
        }
        return;
    }
    for line in &page.lines {
        println!("{line}");
    }
    for (i, option) in page.choices.iter().enumerate() {
        let label = &option.label;
        match &option.why_not {
            Some(why) => println!("  {word} {}: {label} ({why})", i + 1),
            None => println!("  {word} {}: {label}", i + 1),
        }
    }
}

/// Plays one round of the fight with the party's orders made here: strike
/// at the nearest foe, or run for the way out.
pub(super) fn fight_round(world: &mut World, flee: bool) {
    let Some(active) = &world.fight else {
        println!("There is no fight.");
        return;
    };
    let plans = if flee {
        active
            .fight
            .fighters
            .values()
            .filter(|f| f.side == Side::PARTY && f.is_up())
            .map(|f| (f.key, Plan::of([Order::Flee])))
            .collect()
    } else {
        plan_side(&active.fight, Side::PARTY).orders()
    };
    run(world, Command::SubmitPlans { plans });
}

/// Prints the lines the player can say to `person` right now, numbered.
pub(super) fn show_options(world: &World, person: PersonId) {
    if let Some(warning) = world.talk_warning() {
        println!("{warning}");
    } else if let Some(note) = tongue_note(world, person) {
        println!("({note})");
    }
    if let Some(line) = world.npc_line() {
        println!("{}: \"{line}\"", person_name(world, person));
    }
    show_choices(world, person);
}

/// True for a `Said` with an empty reply that a `ConversationEnded` for the
/// same person follows in the same batch. "Says nothing" would read oddly
/// just before "You leave".
pub(super) fn said_nothing_before_leaving(events: &[Event], index: usize) -> bool {
    let Event::Said { person, reply, .. } = &events[index] else {
        return false;
    };
    reply.trim().is_empty()
        && events[index + 1..]
            .iter()
            .any(|e| matches!(e, Event::ConversationEnded { person: left } if left == person))
}

/// Prints the numbered lines the player can say to `person`.
pub(super) fn show_choices(world: &World, person: PersonId) {
    for (i, line) in world.dialogue_options(person).iter().enumerate() {
        if line.label.is_empty() {
            println!("  {}. \"{}\"", i + 1, line.text);
        } else {
            println!("  {}. \"{}\"  [{}]", i + 1, line.text, line.label);
        }
    }
}
