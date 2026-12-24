//! The play commands: travel, the clock, the sheet, the map, people and fights.

use super::*;
use varif_core::{PageAct, TextId};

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

/// Prints the player's tales, and what is known of them here.
pub(super) fn tales(world: &World) {
    println!("  In all: {}", mythos_words(world.mythos()));
    println!("  Here: {}", mythos_words(world.mythos_at(world.party_at)));
    for tale in &world.tales {
        let here = match world.tale_reaches(tale, world.party_at) {
            Some(day) if day <= world.date => "known here".to_string(),
            Some(day) => format!("reaches here on {day}"),
            None => "no road brings it here".to_string(),
        };
        println!("  You {} ({}), {here}.", tale.text, tale.tone.name());
    }
}

/// Prints the player's own page.
pub(super) fn pylgrym(world: &World) {
    for section in world.pylgrym_page() {
        println!("{}", section.title);
        for line in section.about {
            println!("  {line}");
        }
        for row in section.rows {
            let acts: String = row
                .acts
                .iter()
                .map(|act| format!(" [{}]", act.label()))
                .collect();
            println!("  {}: {}{acts}", row.name, row.value);
            if !row.note.is_empty() {
                println!("      {}", row.note);
            }
        }
    }
    println!("Spend a point with skill <name>. See also adhere, profane and renounce.");
}

/// Prints how the player stands with each Beyond, and what it gives them.
pub(super) fn favor(world: &World) {
    for beyond in Beyond::ALL {
        let def = beyond.def();
        let standing = standing_name(world.favor.standing(beyond));
        let gift = match world.favor.gift(beyond) {
            0 => String::new(),
            amount => format!(" {}", def.gift.replace("{}", &amount.to_string())),
        };
        println!("  {}, {}: {standing}.{gift}", beyond.name(), def.of);
    }
}

/// `adhere <beyond>` and `profane <beyond>`: the command for the Beyond
/// named.
pub(super) fn with_beyond(world: &mut World, name: &str, command: fn(Beyond) -> Command) {
    let named = |beyond: &Beyond| beyond.name().eq_ignore_ascii_case(name);
    match Beyond::ALL.into_iter().find(named) {
        Some(beyond) => {
            run(world, command(beyond));
        }
        None => println!("Which Beyond? favor lists the nine."),
    }
}

/// `skill` lists the player's skills, and `skill <name>` spends a point.
pub(super) fn skill(world: &mut World, rest: &str) {
    if rest.is_empty() {
        let Some(sheet) = world.player().and_then(|p| p.sheet.as_ref()) else {
            println!("There is no player.");
            return;
        };
        for skill in Skill::ALL {
            println!(
                "  {:<10} {} of {MAX_RANK}   each rank: {}",
                skill.name(),
                sheet.skill(skill),
                skill.note()
            );
        }
        println!("  Points to spend: {}", sheet.skill_points());
        return;
    }
    let Some(skill) = Skill::ALL
        .into_iter()
        .find(|skill| skill.name().eq_ignore_ascii_case(rest))
    else {
        println!("There is no skill called \"{rest}\".");
        return;
    };
    run(world, Command::RaiseSkill { skill });
}

/// `study` lists what can be studied here, and `study <tongue>` studies it.
pub(super) fn study(world: &mut World, rest: &str) {
    if rest.is_empty() {
        let lessons = world.lessons();
        if lessons.is_empty() {
            println!("There is nothing to study here today.");
        }
        for lesson in lessons {
            let teacher = match lesson.teacher {
                Teacher::Companion(id) => person_name(world, id),
                Teacher::Nedia => "the nedia",
            };
            println!("  {} with {teacher}", lesson.tongue.name());
        }
        return;
    }
    if let Some(tongue) = tongue_named(rest) {
        run(world, Command::Study { tongue });
    }
}

fn tongue_named(name: &str) -> Option<Tongue> {
    let mut all = Tongue::ALL.into_iter();
    let found = all.find(|tongue| tongue.name().eq_ignore_ascii_case(name));
    if found.is_none() {
        println!("There is no tongue called \"{name}\".");
    }
    found
}

/// `scholar <tongue>`.
pub(super) fn scholar(world: &mut World, rest: &str) {
    if let Some(tongue) = tongue_named(rest) {
        run(world, Command::BecomeScholar { tongue });
    }
}

/// `texts`: the texts the player holds, numbered from 1.
pub(super) fn texts(world: &World) {
    if world.library.held.is_empty() {
        println!("You have found no text yet.");
    }
    for (i, (_, text)) in world.library.texts().enumerate() {
        println!("  {}. {}", i + 1, text.title());
    }
}

/// The text with this number in the list `texts` prints.
fn text_numbered(world: &World, rest: &str) -> Option<TextId> {
    let number = rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    let found = number.and_then(|n| world.library.texts().nth(n));
    if found.is_none() {
        println!("Which text? texts lists them by number.");
    }
    found.map(|(id, _)| id)
}

/// `read <number>`.
pub(super) fn read(world: &World, rest: &str) {
    let Some(id) = text_numbered(world, rest) else {
        return;
    };
    for section in world.text_page(id) {
        println!("{}", section.title);
        for row in section.rows {
            println!("  {}", row.name);
        }
        for line in section.about {
            println!("  {line}");
        }
    }
}

/// `study-text <number>`.
pub(super) fn study_text(world: &mut World, rest: &str) {
    let command = text_numbered(world, rest).and_then(|id| PageAct::StudyText(id).command());
    if let Some(command) = command {
        run(world, command);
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

pub(super) fn sheet(world: &World) {
    let Some(person) = world.player() else {
        println!("There is no player.");
        return;
    };
    let Some(sheet) = &person.sheet else {
        println!("{} has no sheet.", person.name);
        return;
    };

    println!("{}", person.name);
    println!("  Role: {}", sheet.role.name());
    println!("  Faction: {}", sheet.faction_label(world));
    if !sheet.secondary.is_empty() {
        println!("  Also: {}", sheet.secondary_list(world));
    }
    if let Some(attitude) = sheet.role.attitude() {
        println!("  Attitude: {attitude}");
    }
    println!(
        "  {} years, {}{} blood, {}",
        sheet.age,
        sheet
            .sex
            .map(|sex| format!("{}, ", sex.name()))
            .unwrap_or_default(),
        sheet.blood.name(),
        sheet.heritage.name()
    );
    println!("  Akstada: {}", sheet.akstada.name());
    println!("  Tongues: {}", sheet.tongue_list());
    let partial = sheet.partial_tongue_list();
    if !partial.is_empty() {
        println!("  Some of: {partial}");
    }
    if sheet.litany {
        println!("  Knows the litany");
    }
    if !sheet.spirit_names.is_empty() {
        println!("  Spirits known by name: {}", sheet.spirit_name_list());
    }
    println!("  Background: {}", sheet.background);
    match varif_core::step_cost(sheet.level) {
        Some(cost) => println!(
            "  Level {}    Deeds {} of {cost} toward the next",
            sheet.level,
            sheet.deeds_in_hand()
        ),
        None => println!("  Level {}", sheet.level),
    }
    if !sheet.skills.is_empty() {
        let skills = sheet.skills.iter();
        let skills: Vec<String> = skills.map(|(s, r)| format!("{} {r}", s.name())).collect();
        println!("  Skills: {}", skills.join(", "));
    }
    if sheet.skill_points() > 0 {
        println!("  Skill points to spend: {}", sheet.skill_points());
    }
    if sheet.level_due() {
        println!("  A night's sleep will bring the next level.");
    }
    println!(
        "  Health {}    Fatigue {}    Resilience {} (max {})",
        sheet.health,
        sheet.fatigue,
        sheet.resilience,
        sheet.max_resilience()
    );
    if sheet.effective_health() != sheet.health {
        println!(
            "  Health while items are carried or worn: {}",
            sheet.effective_health()
        );
    }
    println!(
        "  Vitality {}    Willpower {}    Fortitude {}",
        sheet.vitality(),
        sheet.willpower(),
        sheet.fortitude()
    );
    if sheet.inventory.is_empty() {
        println!("  Carrying nothing.");
    } else {
        println!("  Carrying:");
        for item in &sheet.inventory {
            if item.count == 1 {
                println!("    {} {}", item.rarity.name(), item.name);
            } else {
                println!("    {} {} ({})", item.rarity.name(), item.name, item.count);
            }
        }
    }
    println!(
        "  The party's packs weigh {} of {}.",
        world.party_load(),
        world.party_load_limit()
    );
    for line in world.stores().lines() {
        println!("  {line}");
    }
    for animal in &world.animals {
        let owner = person_name(world, animal.owner);
        let state = match animal.condition.dead {
            true => "dead".to_string(),
            false => format!("health {}", animal.condition.health),
        };
        let kind = animal.mob.name().to_lowercase();
        println!("  {}, a {kind} of {owner}: {state}", animal.name);
    }
    for wagon in &world.wagons {
        let stands = match wagon.stands {
            None => "with the party".to_string(),
            Some(Spot::In(place) | Spot::Beside(place, _)) => {
                format!("standing in {}", world.place_name(place))
            }
            Some(Spot::Road { from, to, along }) => format!(
                "standing {along} from {} on the road to {}",
                world.place_name(from),
                world.place_name(to)
            ),
        };
        println!("  A wagon, {stands}");
    }
    if sheet.equipped.is_empty() {
        println!("  Wearing nothing.");
    } else {
        println!("  Wearing:");
        for worn in &sheet.equipped {
            println!("    {} on the {}", worn.item.name, worn.slot.name());
        }
    }
}

pub(super) fn equip(world: &mut World, rest: &str) {
    const USAGE: &str = "Usage: equip <item> in <slot>, for example: equip Trail Shoes in shoes";
    let Some((item, slot_text)) = rest.rsplit_once(" in ") else {
        println!("{USAGE}");
        return;
    };
    let item = item.trim();
    if item.is_empty() {
        println!("{USAGE}");
        return;
    }
    let Some(slot) = EquipSlot::from_name(slot_text) else {
        println!("There is no slot called \"{slot_text}\".");
        return;
    };
    run(
        world,
        Command::Equip {
            item: item.to_string(),
            slot,
            who: None,
        },
    );
}

pub(super) fn unequip(world: &mut World, rest: &str) {
    if rest.is_empty() {
        println!("Usage: unequip <slot>");
        return;
    }
    let Some(slot) = EquipSlot::from_name(rest) else {
        println!("There is no slot called \"{rest}\".");
        return;
    };
    run(world, Command::Unequip { slot, who: None });
}

pub(super) fn drop_item(world: &mut World, rest: &str) {
    if rest.is_empty() {
        println!("Usage: drop <item>, or drop <n> <item>");
        return;
    }
    let (count, item) = counted(rest);
    run(
        world,
        Command::Drop {
            item: item.to_string(),
            count,
        },
    );
}

/// The merchant the party can deal with: who the player is talking to, or
/// else the first one nearby.
fn merchant_here(world: &World) -> Option<PersonId> {
    let trades = |id: &PersonId| {
        world
            .person(*id)
            .is_some_and(|person| trade_book().merchant(&person.key).is_some())
    };
    match world.conversation {
        Some(speaker) => Some(speaker).filter(trades),
        None => world.nearby_npcs().into_iter().find(trades),
    }
}

/// Prints what the merchant sells, and what they say to the party's things.
fn show_wares(world: &World, person: PersonId) {
    let view = match world.trade_view(person) {
        Ok(view) => view,
        Err(why) => {
            println!("{} is not trading: {why}.", person_name(world, person));
            return;
        }
    };
    println!("{} has:", person_name(world, person));
    for ware in &view.wares {
        println!(
            "  {}, {} copper ({}), {} left",
            ware.label,
            ware.price,
            ware.here.in_words(),
            ware.left
        );
    }
    println!("You have:");
    for line in &view.pack {
        println!("  {} ×{}, {}", line.name, line.count, line.offer);
    }
    if let Some(words) = regard_words(person_name(world, person), view.regard) {
        println!("{words}");
    }
    println!(
        "You have {} copper and they have {}. Your packs weigh {} of {}.",
        view.party_purse,
        view.merchant_purse,
        world.party_load(),
        world.party_load_limit()
    );
    println!("Say buy <n> <thing> or sell <n> <thing>.");
}

/// Handles "wares", "buy [n] <thing>", "sell [n] <thing>" and "drop", which
/// work in a conversation too. False when `line` is none of them.
pub(super) fn trade_line(world: &mut World, line: &str) -> bool {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    match word.to_lowercase().as_str() {
        "drop" => drop_item(world, rest),
        "wares" => match merchant_here(world) {
            Some(person) => show_wares(world, person),
            None => println!("There is no merchant here."),
        },
        "buy" => deal(world, rest, true),
        "sell" => deal(world, rest, false),
        _ => return false,
    }
    true
}

/// Buys or sells a number of one thing, named as the merchant or the pack
/// names it.
fn deal(world: &mut World, rest: &str, buying: bool) {
    let (count, wanted) = counted(rest);
    if wanted.is_empty() {
        println!("Usage: buy <n> <thing>, or sell <n> <thing>");
        return;
    }
    let Some(person) = merchant_here(world) else {
        println!("There is no merchant here.");
        return;
    };
    let named = wanted.to_lowercase();
    let good = trade_book().goods.iter().find(|good| {
        [&good.key, &good.label, &good.item.name]
            .iter()
            .any(|name| name.to_lowercase() == named)
    });
    // One of the party's own animals is sold by its name.
    let animal = world
        .animals
        .iter()
        .find(|animal| !buying && animal.name.to_lowercase() == named)
        .and_then(|animal| {
            let kind = StableGood::Animal(animal.mob.clone());
            let mut goods = trade_book().goods.iter();
            let good = goods.find(|good| good.stable.as_ref() == Some(&kind))?;
            Some(format!("{}/{}", good.key, animal.name))
        });
    let key = animal.or_else(|| good.map(|good| good.key.clone()));
    let Some(key) = key else {
        println!("Nobody deals in \"{wanted}\".");
        return;
    };
    let goods = BTreeMap::from([(key, count)]);
    let (buy, sell) = if buying {
        (goods, BTreeMap::new())
    } else {
        (BTreeMap::new(), goods)
    };
    run(world, Command::Trade { person, buy, sell });
}

/// Splits "3 Salt" into 3 and "Salt"; without a number it is one.
fn counted(rest: &str) -> (u32, &str) {
    rest.split_once(' ')
        .and_then(|(count, thing)| Some((count.parse().ok()?, thing.trim())))
        .unwrap_or((1, rest))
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

pub(super) fn map(world: &World) {
    let here = world.party_at;
    println!("From {}:", world.place_name(here));

    let routes = world.reachable(here);
    if routes.is_empty() {
        println!("  No road leads anywhere from here.");
    }
    for route in &routes {
        let key = world.place(route.to).map_or("?", |p| p.key.as_str());
        let way = if route.roads == 1 {
            "road from here".to_string()
        } else {
            format!(
                "{} roads, first to {}",
                route.roads,
                world.place_name(route.first_step)
            )
        };
        println!(
            "  {} [{}], {}, {} ({})",
            world.place_name(route.to),
            key,
            route.length,
            route.time,
            way
        );
    }

    let cut_off: Vec<&str> = world
        .places
        .iter()
        .enumerate()
        .map(|(i, p)| (PlaceId(i as u32), p))
        .filter(|(id, _)| *id != here && !routes.iter().any(|r| r.to == *id))
        .map(|(_, p)| p.name.as_str())
        .collect();
    if !cut_off.is_empty() {
        println!("No road reaches: {}", cut_off.join(", "));
    }
}

/// Reads "addplace <leagues> <name>" and sends the command.
pub(super) fn add_place(world: &mut World, rest: &str) {
    const USAGE: &str = "Usage: addplace <leagues> <name>, for example: addplace 3 Old Mill Ford";
    let (leagues, name) = match rest.split_once(' ') {
        Some((leagues, name)) => (leagues, name.trim()),
        None => (rest, ""),
    };
    // A decimal is allowed: 0.5 is half a league.
    let Some(length) = leagues
        .parse::<f64>()
        .ok()
        .and_then(Distance::from_leagues_f64)
    else {
        println!("{USAGE}");
        return;
    };
    if name.is_empty() {
        println!("{USAGE}");
        return;
    }
    run(
        world,
        Command::AddPlace {
            name: name.to_string(),
            length,
        },
    );
}

/// Handles "walk" and "walk <site>".
pub(super) fn walk(world: &mut World, rest: &str) {
    let Some(place) = world.place(world.party_at) else {
        println!("The party is nowhere.");
        return;
    };
    if place.sites.is_empty() {
        println!("There is nowhere to walk to in {} yet.", place.name);
        return;
    }

    if rest.is_empty() {
        match world.party_site {
            Some(here) => println!(
                "In {} the party stands at the {}. It can walk to:",
                place.name,
                site_name(Some(place), here)
            ),
            None => println!("In {} the party can walk to:", place.name),
        }
        for (i, site) in place.sites.iter().enumerate() {
            if world.party_site.map(|s| s.index()) != Some(i) {
                println!("  {} [{}] ({:?})", site.name, site.key, site.kind);
            }
        }
        return;
    }

    match place.find_site(rest) {
        Some(to) => {
            run(world, Command::Walk { to });
        }
        None => println!(
            "There is no \"{rest}\" in {}. Type walk to see where the party can go.",
            place.name
        ),
    }
}

/// Handles "reveal crossing <key>" and "reveal area <x> <y> <x> <y>".
pub(super) fn reveal(world: &mut World, rest: &str) {
    let mut words = rest.split_whitespace();
    let knowledge = match words.next() {
        Some("crossing") => Knowledge::Crossing(words.collect::<Vec<_>>().join(" ")),
        Some("area") => {
            let numbers: Option<Vec<i32>> = words.map(|word| word.parse().ok()).collect();
            match numbers.as_deref() {
                Some(&[x1, y1, x2, y2]) => Knowledge::Area {
                    from: MapCell::new(x1, y1),
                    to: MapCell::new(x2, y2),
                },
                _ => {
                    println!("Usage: reveal area <x> <y> <x> <y>");
                    return;
                }
            }
        }
        _ => {
            println!("Usage: reveal crossing <key>, or reveal area <x> <y> <x> <y>");
            return;
        }
    };
    let new = match world.apply(Command::Reveal { knowledge }) {
        Ok(events) => events,
        Err(error) => {
            println!("Refused: {error}.");
            return;
        }
    };
    if new.is_empty() {
        println!("The player knew that already.");
    }
    for event in &new {
        println!("{}", event_line(world, event));
    }
}

/// Handles "crossings".
pub(super) fn crossings(world: &World) {
    if world.crossings.is_empty() {
        println!("No road has a crossing.");
        return;
    }
    for crossing in &world.crossings {
        let (a, b) = crossing.road;
        println!(
            "  {} [{}]: a {}, {}, on the road from {} to {}, {} leagues from {}",
            crossing.name,
            crossing.key,
            crossing.kind.name(),
            crossing.state.name(),
            world.place_name(a),
            world.place_name(b),
            crossing.at.leagues(),
            world.place_name(a)
        );
    }
}

/// Handles "crossing <key> <state>".
pub(super) fn set_crossing(world: &mut World, rest: &str) {
    let words: Vec<&str> = rest.split_whitespace().collect();
    let [key, state] = words.as_slice() else {
        println!("Usage: crossing <key> <intact|damaged|destroyed|closed>");
        return;
    };
    let wanted = state.to_lowercase();
    let Some(state) = CrossingState::ALL
        .into_iter()
        .find(|state| state.name() == wanted)
    else {
        println!("No state \"{wanted}\". Use intact, damaged, destroyed or closed.");
        return;
    };
    run(
        world,
        Command::SetCrossingState {
            crossing: key.to_string(),
            state,
        },
    );
}

/// Handles "known".
pub(super) fn known(world: &World) {
    let crossings: Vec<&str> = world.known.crossings.iter().map(String::as_str).collect();
    if crossings.is_empty() {
        println!("The player knows no crossing.");
    } else {
        println!("Known crossings: {}.", crossings.join(", "));
    }
    println!("Map cells explored: {}.", world.known.explored.len());
}

/// Lists the NPCs at the spot the player stands, numbered for `interact`.
pub(super) fn nearby(world: &World) {
    let people = world.nearby_npcs();
    if people.is_empty() {
        println!("No one is nearby.");
        return;
    }
    match world
        .party_site
        .and_then(|id| world.place(world.party_at).and_then(|place| place.site(id)))
    {
        Some(site) => println!("Nearby, at the {}:", site.name),
        None => println!("Nearby:"),
    }
    for (i, &id) in people.iter().enumerate() {
        let Some(person) = world.person(id) else {
            continue;
        };
        let follower = if person.is_follower() {
            ", follower"
        } else {
            ""
        };
        let mood = match world.standing(id) {
            Some(s) if !s.will_talk() => " - hostile".to_string(),
            Some(s) => format!(" - friendliness {}", s.friendliness),
            None => String::new(),
        };
        println!(
            "  {}. {} ({}{follower}) [{}]{mood}",
            i + 1,
            person.name,
            person.title,
            person.key
        );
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
