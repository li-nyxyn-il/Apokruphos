//! A command-line front end: load a world, type commands, read the events.
//!
//! Run it from the workspace folder with `cargo run`, or pass a data file:
//! `cargo run -- data/world`.
//!
//! `cargo run -- check-data [--strict] [data folder]` checks the data instead
//! and prints its errors and warnings.
//!
//! `cargo run -- gen-npcs --place <key> [options]` makes a batch of NPCs who
//! live there and prints them as people files; `--help` lists the options.
//!
//! `cargo run -- placeholder-maps [maps folder]` writes the placeholder
//! height and biome maps of the slice route into `data/world/maps`.
//!
//! `cargo run -- road-shapes [trace|draft] [--dry-run] [<from> <to>]...`
//! gives roads their shape on the strategic map, the slice's three by
//! default, and writes it into `data/world/roads.ron`.
//!
//! `cargo run --release -- sim-fights [fights] [first seed]` plays 1,000
//! fights against each combat archetype and prints win, break and flee
//! rates; `cargo run --release -- bench-ai [fights]` times the planner in a
//! fight of 16 AI foes against a party of 6.

mod check;
mod gen;
mod placeholder;
mod road_shapes;
mod sim;

use std::io::{self, BufRead, Write};
use std::path::Path;
use std::time::Instant;
use std::{env, fs, process};
use varif_core::combat::{plan_side, Fate, Order, Plan, Side};
use varif_core::command::{INN_COPPER, MAX_WAIT_HOURS, MIN_WAIT_HOURS};
use varif_core::pump;
use varif_core::text::{event_line, person_name, site_name};
use varif_core::{
    load_world_with_quests, read_factions_file, Command, CrossingState, Distance, EquipSlot, Event,
    GameMinutes, Itinerary, Knowledge, MapCell, PersonId, PlaceId, TimeMode, TravelMode, World,
    MAX_TIME_SCALE, MIN_TIME_SCALE,
};

const DEFAULT_DATA: &str = "data/world";
/// A map with many loops has hundreds of ways between two places. Only this
/// many, the quickest, are offered.
const MAX_WAYS: usize = 5;

/// The command list. The numbers come from the rules, so they cannot drift.
fn help() -> String {
    format!(
        "\
Commands:
  look            describe where the party is and where the roads lead
  sheet           show the player character
  go <hours> <place>
                  travel that many hours toward a place (a league an hour
                  on foot, two on horseback, one and a quarter by caravan),
                  by key or by name; if no road runs straight there you are
                  offered the ways and asked before each leg (y/n); on a
                  longer road the party stops after those hours, and you
                  enter another number of hours or camp;
                  fatigue accrues by the minute: half a point an hour on
                  foot, a quarter on horseback or by caravan;
                  when someone where you arrive could join the party, you
                  are asked whether to recruit them (y/n)
  nearby          list the NPCs at the spot the player stands, followers too
  interact <npc>  talk to a nearby NPC, by key, by name, or by its number
                  from nearby; pick a line by number, or bye to leave.
                  One too hostile to talk to opens a fight instead
  attack <npc>    attack a nearby NPC, which opens a fight; a fight also
                  opens with someone too hostile to talk to
  fight           play one round: each of the party goes for the nearest
                  foe and strikes twice
  flee            play one round in which the party runs for the way out
  autofight       play the fight out to the end
  fate <choice>   once the party has won: kill, rob, capture or leave the
                  next fallen foe
  map             list every place the roads can take the party to
  walk            list the places inside the city the party can walk to
  walk <site>     walk to one of them, by key or by name
  addplace <leagues> <name>
                  put a new place on the map, a road of that many leagues
                  from where the party stands; 0.5 is half a league
  camp            pitch camp; this takes an hour and does not sleep
  rest            sleep eight hours in camp; spends one food, one water
                  and one wood
  pack            pack up the camp; this takes an hour
  wait <hours>    wait from {MIN_WAIT_HOURS} to {MAX_WAIT_HOURS} hours; on the road an encounter
                  stops the wait and the rest of the order is not spent
  step            pass one hour
  travel          show how the party travels
  travel <mode>   travel on foot, on horseback or by caravan: foot, horse
                  or caravan
  mode            show whether the clock is real time or turn-based
  mode real       follow elapsed minutes from this program, while the
                  clock is not paused; the game never reads the clock itself
  mode turn       ignore elapsed minutes; time moves when a command spends
                  it, or on step
  scale           show how many game minutes pass per real minute
  scale <n>       set that, from {MIN_TIME_SCALE} to {MAX_TIME_SCALE}; 1 matches the wall clock.
                  Camp, sleep, travel, wait, and step are not sped up
  sleep           sleep eight hours at an inn for {INN_COPPER} copper, or at a
                  residence for free
  write <text>    add a journal entry
  journal         read the journal
  sky             name tonight's constellations; the sky turns at noon
  equip <item> in <slot>
                  wear an item from the pack. Slots: shoes, legs, body,
                  arms, gloves, head, back, main hand, off hand, robes, neck
  unequip <slot>  put a worn item back in the pack
  use <item>      use an item in the pack; it stays there
  reveal crossing <key>
                  tell the player of a crossing, as a guide or a map would
  reveal area <x> <y> <x> <y>
                  mark the map cells between two corners explored
  known           list the crossings the player knows, and how many map
                  cells they have explored
  crossings       list the crossings on the roads and the state of each
  crossing <key> <state>
                  set a crossing intact, damaged, destroyed or closed
  save <file>     write the whole world to a file
  help            show this list
  quit            leave"
    )
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if let Some(code) = run_tool(&args) {
        process::exit(code);
    }
    let path = env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_DATA.to_string());
    let mut world = load_data(&path);

    println!("{}\n", help());
    look(&world);

    let stdin = io::stdin();
    let mut asking = Asking::Nothing;
    // The stops still to come after the leg the party is walking now.
    let mut heading: Vec<PlaceId> = Vec::new();
    // Where the party was when the loop last looked, to notice an arrival.
    let mut seen_at = world.party_at;
    let mut host_clock = HostClock {
        last: Instant::now(),
        carry_ms: 0,
    };
    loop {
        pass_elapsed(&mut world, &mut host_clock);
        // Just arrived somewhere: first ask about anyone who could join.
        if world.journey.is_none() && world.party_at != seen_at {
            seen_at = world.party_at;
            let offers = world.recruit_offers();
            if !offers.is_empty() && matches!(asking, Asking::Nothing) {
                asking = Asking::Recruit(offers);
            }
        }

        // Arrived at a stop on the way somewhere further: ask about the next leg.
        if world.journey.is_none() && !heading.is_empty() && matches!(asking, Asking::Nothing) {
            asking = Asking::NextStop {
                stops: std::mem::take(&mut heading),
                first_leg: false,
                hours: 0,
            };
        }

        prompt(&world, &asking);
        io::stdout().flush().ok();

        let mut line = String::new();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => break, // end of input
            Ok(_) => {}
        }
        let line = line.trim();
        let answer = line.to_lowercase();
        if answer == "quit" || answer == "exit" {
            break;
        }

        if let Some(person) = world.conversation {
            answer_in_conversation(&mut world, person, &answer);
            continue;
        }
        if world.journey.is_some() && !is_clock_command(&answer) {
            answer_on_the_road(&mut world, &answer);
            continue;
        }
        let question = std::mem::replace(&mut asking, Asking::Nothing);
        if let Some(next) = answer_question(&mut world, question, &answer, &mut heading) {
            asking = next;
            continue;
        }
        if !run_line(&mut world, line, &mut host_clock, &mut asking) {
            break;
        }
    }
}

/// Runs a tool named by the first argument, such as `check-data`, and gives
/// its exit code; `None` when the arguments name no tool.
fn run_tool(args: &[String]) -> Option<i32> {
    let rest = args.get(2..).unwrap_or_default();
    Some(match args.get(1).map(String::as_str)? {
        "check-data" => check::run(rest),
        "gen-npcs" => gen::run(rest),
        "placeholder-maps" => placeholder::run(rest),
        "road-shapes" => road_shapes::run(rest),
        "sim-fights" => sim::run_sim(rest),
        "bench-ai" => sim::run_bench(rest),
        _ => return None,
    })
}

/// Loads the world at `path`, with the people, factions, quests, map layout
/// and maps beside it, as the game does. Ends the program if any of the
/// world itself cannot be read.
fn load_data(path: &str) -> World {
    let text = match varif_core::read_world_text(Path::new(&path)) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("Could not open {path}: {error}");
            process::exit(1);
        }
    };
    let people = match varif_core::read_people_dir(&Path::new(&path).with_file_name("people")) {
        Ok(people) => people,
        Err(error) => {
            eprintln!("Could not read the people files beside {path}: {error}");
            process::exit(1);
        }
    };
    let factions = match read_factions_file(Path::new(&path)) {
        Ok(factions) => factions,
        Err(error) => {
            eprintln!("Could not read the factions file beside {path}: {error}");
            process::exit(1);
        }
    };
    let quests = match varif_core::read_quests_dir(&Path::new(&path).with_file_name("quests")) {
        Ok(quests) => quests,
        Err(error) => {
            eprintln!("Could not read the quest files beside {path}: {error}");
            process::exit(1);
        }
    };
    let mut world = match load_world_with_quests(&text, factions.as_deref(), &people, &quests) {
        Ok(world) => world,
        Err(error) => {
            eprintln!("Could not load {path}: {error}");
            process::exit(1);
        }
    };
    // The sun's latitude follows the map (`map_layout.ron` beside the data),
    // as in the game.
    match varif_core::layout::MapLayout::read(&Path::new(&path).with_file_name("map_layout.ron")) {
        Ok(layout) => world.set_map_layout(&layout),
        Err(error) => eprintln!("Could not read the map layout beside {path}: {error}"),
    }
    // Encounters come from the biome tables along each road's line, read
    // from the maps in the data, as in the game.
    match varif_core::WorldMaps::read(&Path::new(&path).join("maps")) {
        Ok(maps) => match varif_core::parse_world_file(&text) {
            Ok(file) => {
                let gen = varif_core::WorldGen::new(world.game_seed(), &file, maps);
                world.set_road_biomes(varif_core::encounter::road_biome_profiles(&gen));
                world.set_field_biomes(varif_core::encounter::FieldBiomes::of(&gen.maps));
            }
            Err(error) => eprintln!("Could not read the roads of {path}: {error}"),
        },
        Err(error) => eprintln!("Could not read the maps in {path}: {error}"),
    }
    world
}

/// Asks what the program is waiting on.
fn prompt(world: &World, asking: &Asking) {
    match asking {
        _ if world.conversation.is_some() => {
            let options = world.dialogue_options(world.conversation.unwrap()).len();
            if options == 0 {
                print!("Nothing to say. (bye to leave) ");
            } else {
                print!("Say which? (1-{options}, or bye) ");
            }
        }
        // On the road the order is a number of hours, or camp. Once camped,
        // the question is whether to sleep.
        _ if world.journey.is_some() && world.camped => print!("Sleep in camp? (y/n) "),
        _ if world.journey.is_some() => {
            let left = world.journey.unwrap().left();
            print!("On the road, {left} left. Hours to travel, camp, or wait? ")
        }
        Asking::WhichWay { routes, .. } => {
            print!("Which way? (1-{}, or n to stay) ", routes.len())
        }
        Asking::Recruit(offers) => {
            let name = world.person(offers[0]).map_or("them", |p| p.name.as_str());
            print!("Recruit {name} into the party? (y/n) ");
        }
        Asking::NextStop {
            stops,
            first_leg,
            hours,
        } => {
            let name = world.place_name(stops[0]);
            if *first_leg {
                print!("Travel to {name} first, for {hours} hours? (y/n) ");
            } else {
                print!("Continue on to {name}? Enter hours, or n to stay. ");
            }
        }
        Asking::Nothing => print!("\n> "),
    }
}

/// Takes an answer while talking to `person`: a line's number, or bye.
fn answer_in_conversation(world: &mut World, person: PersonId, answer: &str) {
    match answer {
        "bye" | "leave" | "n" | "no" => {
            run(world, Command::EndConversation);
        }
        _ => match answer.parse::<usize>() {
            Ok(n) if n >= 1 && n <= world.dialogue_options(person).len() => {
                // The reply was just printed, so only the choices follow.
                if run(world, Command::Say { line: n - 1 }) {
                    show_choices(world, person);
                }
            }
            _ => println!("Answer with the number of a line, or bye to leave."),
        },
    }
}

/// Takes an answer on the road: hours to travel or camp, or, once camped,
/// whether to sleep.
fn answer_on_the_road(world: &mut World, answer: &str) {
    if world.camped {
        match answer {
            "y" | "yes" => {
                run(world, Command::Rest);
            }
            "n" | "no" => {
                run(world, Command::PackUp);
            }
            _ => println!("Answer y to sleep or n to pack up."),
        }
    } else {
        match answer {
            "camp" | "c" => {
                run(world, Command::MakeCamp);
            }
            _ => match answer.parse::<u32>() {
                Ok(hours) if hours >= 1 => {
                    let to = world.journey.unwrap().to;
                    run(
                        world,
                        Command::Travel {
                            to,
                            time: GameMinutes::from_hours(hours),
                        },
                    );
                }
                _ => println!("Enter the hours to travel, or camp."),
            },
        }
    }
}

/// Takes the answer to `question`, and gives the question still waiting
/// after it (which may be the same one, asked again). `None` when nothing
/// was asked, so the line is a command.
fn answer_question(
    world: &mut World,
    question: Asking,
    answer: &str,
    heading: &mut Vec<PlaceId>,
) -> Option<Asking> {
    let mut asking = Asking::Nothing;
    match question {
        Asking::Nothing => return None,
        Asking::Recruit(mut offers) => {
            match answer {
                "y" | "yes" => {
                    run(
                        world,
                        Command::Recruit {
                            person: offers.remove(0),
                        },
                    );
                }
                "n" | "no" => {
                    let person = offers.remove(0);
                    let name = world.person(person).map_or("They", |p| p.name.as_str());
                    println!("{name} stays behind.");
                }
                _ => println!("Answer y or n."),
            }
            if !offers.is_empty() {
                asking = Asking::Recruit(offers);
            }
        }
        Asking::WhichWay { routes, hours } => match answer.parse::<usize>() {
            Ok(n) if (1..=routes.len()).contains(&n) => {
                let stops = routes[n - 1].stops.clone();
                println!(
                    "The party takes the way through {}.",
                    through(world, &stops)
                );
                *heading = set_out(world, stops, hours);
            }
            _ if answer == "n" || answer == "no" => stay(world),
            _ => {
                println!("Answer with the number of a way, or n to stay.");
                asking = Asking::WhichWay { routes, hours };
            }
        },
        Asking::NextStop {
            stops,
            first_leg,
            hours,
        } => {
            if first_leg {
                match answer {
                    "y" | "yes" => *heading = set_out(world, stops, hours),
                    "n" | "no" => stay(world),
                    _ => {
                        println!("Answer y or n.");
                        asking = Asking::NextStop {
                            stops,
                            first_leg,
                            hours,
                        };
                    }
                }
            } else {
                match answer {
                    "n" | "no" => stay(world),
                    _ => match answer.parse::<u32>() {
                        Ok(hours) if hours >= 1 => {
                            *heading = set_out(world, stops, hours);
                        }
                        _ => {
                            println!("Enter the hours to travel, or n to stay.");
                            asking = Asking::NextStop {
                                stops,
                                first_leg,
                                hours: 0,
                            };
                        }
                    },
                }
            }
        }
    }
    Some(asking)
}

/// Runs one command line. False when the player quits.
fn run_line(
    world: &mut World,
    line: &str,
    host_clock: &mut HostClock,
    asking: &mut Asking,
) -> bool {
    // Split "go Atzhaim" into the word "go" and the rest, "Atzhaim".
    let (word, rest) = match line.split_once(' ') {
        Some((word, rest)) => (word, rest.trim()),
        None => (line, ""),
    };

    match word {
        "" => {}
        "quit" | "exit" => return false,
        "help" => println!("{}", help()),
        "look" => look(world),
        "nearby" => nearby(world),
        "interact" | "talk" => interact(world, rest),
        "attack" => attack(world, rest),
        "fight" => fight_round(world, false),
        "flee" => fight_round(world, true),
        "autofight" => {
            run(world, Command::AutoResolve);
        }
        "fate" => fate(world, rest),
        "sheet" => sheet(world),
        "journal" => journal(world),
        "sky" => sky(world),
        "map" => map(world),
        "walk" => walk(world, rest),
        "addplace" => add_place(world, rest),
        "camp" => {
            run(world, Command::MakeCamp);
        }
        "rest" => {
            run(world, Command::Rest);
        }
        "pack" => {
            run(world, Command::PackUp);
        }
        "wait" => wait(world, rest),
        "step" => {
            run(world, Command::Step);
        }
        "mode" | "time" => set_mode(world, rest),
        "travel" => set_travel_mode(world, rest),
        "scale" => set_scale(world, host_clock, rest),
        "sleep" => {
            run(world, Command::Sleep);
        }
        "write" => {
            run(
                world,
                Command::WriteJournal {
                    text: rest.to_string(),
                },
            );
        }
        "equip" => equip(world, rest),
        "unequip" => unequip(world, rest),
        "use" => {
            if rest.is_empty() {
                println!("Usage: use <item>");
            } else {
                run(
                    world,
                    Command::Use {
                        item: rest.to_string(),
                    },
                );
            }
        }
        "reveal" => reveal(world, rest),
        "known" => known(world),
        "crossings" => crossings(world),
        "crossing" => set_crossing(world, rest),
        "go" => *asking = go(world, rest),
        "save" if rest.is_empty() => println!("Save to which file?"),
        "save" => match world.to_ron() {
            Ok(saved) => match fs::write(rest, saved) {
                Ok(()) => println!("Saved to {rest}."),
                Err(error) => println!("Could not write {rest}: {error}"),
            },
            Err(error) => println!("Could not save: {error}"),
        },
        other => println!("Unknown command \"{other}\". Type help for the list."),
    }
    true
}

/// A question the program is waiting for the player to answer.
enum Asking {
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
fn run(world: &mut World, command: Command) -> bool {
    match world.apply(command) {
        Ok(events) => {
            for (i, event) in events.iter().enumerate() {
                if event.unseen() || said_nothing_before_leaving(&events, i) {
                    continue;
                }
                println!("{}", event_line(world, event));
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
fn go(world: &mut World, rest: &str) -> Asking {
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
fn set_out(world: &mut World, stops: Vec<PlaceId>, hours: u32) -> Vec<PlaceId> {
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

fn stay(world: &World) {
    println!("The party stays at {}.", world.place_name(world.party_at));
}

/// The places a route passes on the way, without its destination.
fn through(world: &World, stops: &[PlaceId]) -> String {
    let passed = &stops[..stops.len().saturating_sub(1)];
    passed
        .iter()
        .map(|&id| world.place_name(id))
        .collect::<Vec<_>>()
        .join(", ")
}

fn length(route: &Itinerary) -> String {
    format!("{}, {}", route.length, route.time)
}

/// Real time the host has measured and not yet handed to the world clock.
struct HostClock {
    last: Instant,
    carry_ms: u128,
}

/// Passes the real time this process has seen since the last call, through
/// the same pump as the game: the world's time scale turns it into whole
/// game seconds, so a walk moves as it does in the game. The core does not
/// read the operating system clock. In turn-based mode, and while the clock
/// is paused, the gap is dropped.
fn pass_elapsed(world: &mut World, clock: &mut HostClock) {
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

fn is_clock_command(answer: &str) -> bool {
    matches!(
        answer.split_whitespace().next(),
        Some("wait" | "step" | "mode" | "time" | "scale")
    )
}

fn wait(world: &mut World, rest: &str) {
    match rest.parse::<u32>() {
        Ok(hours) => {
            run(world, Command::Wait { hours });
        }
        Err(_) => println!("Wait from {MIN_WAIT_HOURS} to {MAX_WAIT_HOURS} hours: wait <hours>."),
    }
}

fn set_mode(world: &mut World, rest: &str) {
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
fn set_travel_mode(world: &mut World, rest: &str) {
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

fn set_scale(world: &mut World, clock: &mut HostClock, rest: &str) {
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

fn clock_line(world: &World) -> String {
    let paused = if world.clock_paused { ", paused" } else { "" };
    format!(
        "{}, {:02}:{:02} ({}, {}×){paused}",
        world.date, world.hour, world.minute, world.time_mode, world.time_scale
    )
}

fn sheet(world: &World) {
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
        "  {} years, {} blood, {}",
        sheet.age,
        sheet.blood.name(),
        sheet.heritage.name()
    );
    println!("  Akstada: {}", sheet.akstada.name());
    println!("  Tongues: {}", sheet.tongue_list());
    println!("  Background: {}", sheet.background);
    println!("  Level {}", sheet.level);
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
    if sheet.equipped.is_empty() {
        println!("  Wearing nothing.");
    } else {
        println!("  Wearing:");
        for worn in &sheet.equipped {
            println!("    {} on the {}", worn.item.name, worn.slot.name());
        }
    }
}

fn equip(world: &mut World, rest: &str) {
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
        },
    );
}

fn unequip(world: &mut World, rest: &str) {
    if rest.is_empty() {
        println!("Usage: unequip <slot>");
        return;
    }
    let Some(slot) = EquipSlot::from_name(rest) else {
        println!("There is no slot called \"{rest}\".");
        return;
    };
    run(world, Command::Unequip { slot });
}

fn look(world: &World) {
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

fn sky(world: &World) {
    let majors: Vec<&str> = world.sky.majors().iter().map(|a| a.name()).collect();
    let minors: Vec<&str> = world.sky.minors().iter().map(|m| m.name()).collect();
    println!("Tonight the Akstada are {}.", majors.join(", "));
    println!("Among the lesser stars: {}.", minors.join(", "));
}

fn journal(world: &World) {
    if world.journal.is_empty() {
        println!("The journal is empty.");
    }
    for entry in &world.journal {
        println!("{}, at {}", entry.date, world.place_name(entry.at));
        println!("  {}", entry.text);
    }
}

fn map(world: &World) {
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
fn add_place(world: &mut World, rest: &str) {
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
fn walk(world: &mut World, rest: &str) {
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
fn reveal(world: &mut World, rest: &str) {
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
fn crossings(world: &World) {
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
fn set_crossing(world: &mut World, rest: &str) {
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
fn known(world: &World) {
    let crossings: Vec<&str> = world.known.crossings.iter().map(String::as_str).collect();
    if crossings.is_empty() {
        println!("The player knows no crossing.");
    } else {
        println!("Known crossings: {}.", crossings.join(", "));
    }
    println!("Map cells explored: {}.", world.known.explored.len());
}

/// Lists the NPCs at the spot the player stands, numbered for `interact`.
fn nearby(world: &World) {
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
fn interact(world: &mut World, rest: &str) {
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
fn attack(world: &mut World, rest: &str) {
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
fn fate(world: &mut World, rest: &str) {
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

/// Plays one round of the fight with the party's orders made here: strike
/// at the nearest foe, or run for the way out.
fn fight_round(world: &mut World, flee: bool) {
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
fn show_options(world: &World, person: PersonId) {
    if let Some(line) = world.npc_line() {
        println!("{}: \"{line}\"", person_name(world, person));
    }
    show_choices(world, person);
}

/// True for a `Said` with an empty reply that a `ConversationEnded` for the
/// same person follows in the same batch. "Says nothing" would read oddly
/// just before "You leave".
fn said_nothing_before_leaving(events: &[Event], index: usize) -> bool {
    let Event::Said { person, reply, .. } = &events[index] else {
        return false;
    };
    reply.trim().is_empty()
        && events[index + 1..]
            .iter()
            .any(|e| matches!(e, Event::ConversationEnded { person: left } if left == person))
}

/// Prints the numbered lines the player can say to `person`.
fn show_choices(world: &World, person: PersonId) {
    for (i, line) in world.dialogue_options(person).iter().enumerate() {
        if line.label.is_empty() {
            println!("  {}. \"{}\"", i + 1, line.text);
        } else {
            println!("  {}. \"{}\"  [{}]", i + 1, line.text, line.label);
        }
    }
}
