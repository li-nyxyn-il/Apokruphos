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
//! height and biome maps of the slice route. Do not run it on
//! `data/world/maps`: the committed maps are the sculpt.
//!
//! `cargo run -- road-shapes [trace|draft] [--dry-run] [<from> <to>]...`
//! gives roads their shape on the strategic map, the slice's three by
//! default, and writes it into `data/world/roads.ron`.
//!
//! `cargo run --release -- town-ground [data folder]` takes the towns' copies
//! of the ground's heights again, as after a new height map.
//!
//! `cargo run --release -- sim-fights [fights] [first seed]` plays 1,000
//! fights against each combat archetype and prints win, break and flee
//! rates; `cargo run --release -- bench-ai [fights]` times the planner in a
//! fight of 16 AI foes against a party of 6. `cargo run --release --
//! sim-arms [fights] [a side]` weighs the kinds of weapon against each other,
//! and a party against more and more foes, in fights in real time.

mod check;
mod commands;
mod gen;
mod placeholder;
mod road_shapes;
mod survey_water;
mod sim;
mod town_ground;

use commands::*;
use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::time::Instant;
use std::{env, fs, process};
use varif_core::combat::{plan_side, Fate, Order, Plan, Side};
use varif_core::command::{INN_COPPER, MAX_WAIT_HOURS, MIN_WAIT_HOURS};
use varif_core::pump;
use varif_core::text::{event_line, person_name, site_name, tongue_note};
use varif_core::trade::regard_words;
use varif_core::{
    load_world_with_quests, mythos_words, read_factions_file, standing_name, trade_book, Beyond,
    Command, CrossingState, Distance, EquipSlot, Event, GameMinutes, GameSave, Itinerary,
    Knowledge, MapCell, MapMark, MarkedSpot, PersonId, PlaceId, Skill, Spot, StableGood, Teacher,
    TimeMode, Tongue, TravelMode, World, MAX_RANK, MAX_TIME_SCALE, MIN_TIME_SCALE,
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
  wares           list what the merchant here buys and sells, and the prices;
                  this, buy, sell and drop also work while talking
  buy <n> <thing> buy that many from them, for a quarter of an hour
  sell <n> <thing>
                  sell them that many
  attack <npc>    attack a nearby NPC, which opens a fight; a fight also
                  opens with someone too hostile to talk to
  fight           play one round: each of the party goes for the nearest
                  foe and strikes twice
  flee            play one round in which the party runs for the way out
  autofight       play the fight out to the end
  pay             before the first blow, pay the kin of someone you murdered
                  and end the fight, when they would take it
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
  rite            in camp, list who could speak the rite over what haunts you,
                  with their odds
  rite <number>   speak that one; a mistake wakes the spirit
  skill           show your skills and the points you have to spend
  skill <name>    spend a point on the next rank of one
  study           list the tongues you can study here today
  study <tongue>  study one: an evening in camp with a companion who
                  speaks it, or a day at a nedia; one lesson a day
  watch           in camp, show who sits up by the fire; wraiths keep away
                  from a watched camp, but the watcher gets no rest
  watch <name>    set the watcher; watch nobody ends the watch
  company         list who follows you and who goes with you
  company <n>     do the one with that number
  evening         in camp, how the evening is spent and who does its work
  evening <n>     make the change with that number
  camped          leave the camp standing, or see how it does without you
  camped <n>      do the one with that number
  captives        list your captives and what you can do with each
  captives <n>    do the one with that number
  dead            list the dead here and what you can do for each
  dead <n>        do the one with that number
  pack            pack up the camp; this takes an hour
  wait <hours>    wait from {MIN_WAIT_HOURS} to {MAX_WAIT_HOURS} hours; on the road an encounter
                  stops the wait and the rest of the order is not spent
  step            pass one hour
  travel          show how the party travels
  travel <mode>   travel on foot, on horseback or by caravan: foot, horse
                  or caravan. Riding takes a horse for each member, and a
                  caravan a wagon and two oxen; stables sell them
  uncaravan       give up the party's places in a merchants' caravan; ask a
                  merchant for them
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
  pylgrym         your own page: level, skills, tales, standings and tongues
  favor           how you stand with each of the Beyonds
  penance         do penance at the krypt of a Beyond that has forsaken you
  adhere <beyond> adhere to its Apokruphal teaching, once you have found it
  profane <beyond> perform a profane rite of a teaching you adhere to
  renounce        renounce a teaching at its Beyond's krypt
  texts           the texts you hold
  read <number>   read one, as well as you know its tongue
  study-text <number>
                  study one as a Scholar of its tongue
  scholar <tongue> become a Scholar, with what it asks for
  tales           the tales people tell of you, and where they have got to
  sky             name tonight's constellations; the sky turns at noon
  equip <item> in <slot>
                  wear an item from the pack. Slots: shoes, legs, body,
                  arms, gloves, head, back, main hand, off hand, robes, neck
  unequip <slot>  put a worn item back in the pack
  use <item>      use an item in the pack; it stays there
  drop <item>     leave one behind for good
  drop <n> <item> leave that many behind
  reveal crossing <key>
                  tell the player of a crossing, as a guide or a map would
  reveal area <x> <y> <x> <y>
                  mark the map cells between two corners explored
  reveal mark <key> <x> <y> <name>
                  mark a map cell on the player's map
  unmark <key>    take a mark off the player's map
  known           list the crossings the player knows, how many map
                  cells they have explored and what they have marked
  crossings       list the crossings on the roads and the state of each
  crossing <key> <state>
                  set a crossing intact, damaged, destroyed or closed
  save <file>     write the whole world to a file
  load <file>     go back to a game written with save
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

        if world.pylgrym_dead() {
            asking = Asking::Nothing;
            heading.clear();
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

        // The telling is over: only a save goes on from here.
        if world.pylgrym_dead() {
            match line.strip_prefix("load ").map(str::trim) {
                Some(file) if !file.is_empty() => match load_save(&mut world, file, &path) {
                    Ok(()) => {
                        seen_at = world.party_at;
                        println!("Loaded {file}.\n");
                        look(&world);
                    }
                    Err(error) => println!("{error}"),
                },
                _ => println!("This telling is over: load <file>, or quit."),
            }
            continue;
        }

        if let Some(person) = world.conversation {
            answer_in_conversation(&mut world, person, line);
            continue;
        }
        if (world.is_held() || world.is_barred()) && !is_clock_command(&answer) {
            answer_as_a_captive(&mut world, &answer);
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
        // Here and not in `run_line`: what the loop remembers of the old game
        // goes with it.
        if let Some(file) = line
            .strip_prefix("load")
            .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            match file.trim() {
                "" => println!("Load which file?"),
                file => match load_save(&mut world, file, &path) {
                    Ok(()) => {
                        seen_at = world.party_at;
                        println!("Loaded {file}.\n");
                        look(&world);
                    }
                    Err(error) => println!("{error}"),
                },
            }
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
        "survey-water" => survey_water::run(rest),
        "town-ground" => town_ground::run(rest),
        "sim-fights" => sim::run_sim(rest),
        "sim-arms" => sim::run_arms(rest),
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
    add_maps(&mut world, path, &text);
    world
}

/// Gives `world` what the maps beside the data at `path` hold, which no save
/// carries. `text` is the world file at `path`.
fn add_maps(world: &mut World, path: &str, text: &str) {
    // The sun's latitude follows the map (`map_layout.ron` beside the data),
    // as in the game.
    match varif_core::layout::MapLayout::read(&Path::new(&path).with_file_name("map_layout.ron")) {
        Ok(layout) => world.set_map_layout(&layout),
        Err(error) => eprintln!("Could not read the map layout beside {path}: {error}"),
    }
    // Encounters come from the biome tables along each road's line, read
    // from the maps in the data, as in the game.
    match varif_core::WorldMaps::read(&Path::new(&path).join("maps")) {
        Ok(maps) => match varif_core::parse_world_file(text) {
            Ok(file) => {
                let gen = varif_core::WorldGen::new(world.game_seed(), &file, maps);
                world.set_road_biomes(varif_core::encounter::road_biome_profiles(&gen));
                world.set_stones(gen.stones());
                world.set_field_biomes(varif_core::encounter::FieldBiomes::of(&gen.maps));
            }
            Err(error) => eprintln!("Could not read the roads of {path}: {error}"),
        },
        Err(error) => eprintln!("Could not read the maps in {path}: {error}"),
    }
}

/// Puts the game saved in `file` in place of `world`, with the maps of the
/// data at `path`. It reads what `save` writes, and the 3D game's saves,
/// whose ground it leaves out. On an error `world` is as it was.
fn load_save(world: &mut World, file: &str, path: &str) -> Result<(), String> {
    let saved =
        fs::read_to_string(file).map_err(|error| format!("Could not read {file}: {error}"))?;
    let save =
        GameSave::from_ron(&saved).map_err(|error| format!("Could not load {file}: {error}"))?;
    let text = varif_core::read_world_text(Path::new(path))
        .map_err(|error| format!("Could not open {path}: {error}"))?;
    let mut loaded = save.world;
    add_maps(&mut loaded, path, &text);
    loaded.take_leaguestones_of(world);
    *world = loaded;
    Ok(())
}

/// Asks what the program is waiting on.
fn prompt(world: &World, asking: &Asking) {
    if let Some(page) = world.closing_page() {
        println!("\n  {}", page.name);
        for line in &page.lines {
            println!("  {line}");
        }
        print!("\nLoad which save? (load <file>, or quit) ");
        return;
    }
    match asking {
        _ if world.conversation.is_some() => {
            let options = world.dialogue_options(world.conversation.unwrap()).len();
            if options == 0 {
                print!("Nothing to say. (bye to leave) ");
            } else {
                print!("Say which? (1-{options}, or bye) ");
            }
        }
        _ if world.is_held() || world.is_barred() => {
            let Some(page) = world.pressing_page() else {
                return;
            };
            println!("\n  {}", page.title);
            for line in &page.lines {
                println!("  {line}");
            }
            for (i, option) in page.choices.iter().enumerate() {
                match &option.why_not {
                    Some(why) => println!("  {}. {} [{why}]", i + 1, option.label),
                    None => println!("  {}. {}", i + 1, option.label),
                }
            }
            print!("What now? (1-{}) ", page.choices.len());
        }
        // On the road the order is a number of hours, or camp. Once camped,
        // the question is whether to sleep.
        _ if world.journey.is_some() && world.camped => {
            for line in world.stores().lines() {
                println!("{line}");
            }
            print!("Sleep in camp? (y/n) ")
        }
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

/// Takes an answer while talking to `person`: a line's number, a trade
/// command, or bye.
fn answer_in_conversation(world: &mut World, person: PersonId, line: &str) {
    if trade_line(world, line) {
        return;
    }
    let answer = line.to_lowercase();
    match answer.as_str() {
        "bye" | "leave" | "n" | "no" => {
            run(world, Command::EndConversation);
        }
        _ => match answer.parse::<usize>() {
            Ok(n) if n >= 1 && n <= world.dialogue_options(person).len() => {
                // The reply was just printed, so only the choices follow.
                if run(world, Command::Say { line: n - 1 }) {
                    // At a fireside somebody else may have answered.
                    if let Some(speaker) = world.conversation {
                        show_choices(world, speaker);
                    }
                }
            }
            _ => println!("Answer with the number of a line, or bye to leave."),
        },
    }
}

/// Takes the choice of a captive, or of a party the guards have stopped, by its
/// number on the page.
fn answer_as_a_captive(world: &mut World, answer: &str) {
    let choices = world.pressing_page().map(|page| page.choices);
    let choice = answer.parse::<usize>().ok().and_then(|n| {
        let choices = choices.unwrap_or_default();
        choices.into_iter().nth(n.checked_sub(1)?)
    });
    match choice {
        Some(option) => {
            run(world, option.command);
        }
        None => println!("Answer with the number of a choice."),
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
            _ if answer.split_whitespace().next() == Some("rite") => {
                rite(world, answer["rite".len()..].trim())
            }
            _ if answer.split_whitespace().next() == Some("watch") => {
                watch(world, answer["watch".len()..].trim())
            }
            _ if answer.split_whitespace().next() == Some("evening") => {
                evening(world, answer["evening".len()..].trim())
            }
            _ if answer.split_whitespace().next() == Some("company") => {
                company(world, answer["company".len()..].trim())
            }
            _ if answer.split_whitespace().next() == Some("camped") => {
                standing_camp(world, answer["camped".len()..].trim())
            }
            _ if answer.split_whitespace().next() == Some("captives") => {
                captives(world, answer["captives".len()..].trim())
            }
            _ if answer.split_whitespace().next() == Some("dead") => {
                dead(world, answer["dead".len()..].trim())
            }
            _ => println!("Answer y to sleep or n to pack up. Or type evening, watch or rite."),
        }
    } else {
        match answer {
            "camp" | "c" => {
                run(world, Command::MakeCamp);
            }
            _ if answer.split_whitespace().next() == Some("dead") => {
                dead(world, answer["dead".len()..].trim())
            }
            _ if answer.split_whitespace().next() == Some("camped") => {
                standing_camp(world, answer["camped".len()..].trim())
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
                _ => println!("Enter the hours to travel, or camp, camped or dead."),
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
        "pay" => {
            run(world, Command::PayBloodPrice);
        }
        "fate" => fate(world, rest),
        "sheet" => sheet(world),
        "journal" => journal(world),
        "pylgrym" => pylgrym(world),
        "tales" => tales(world),
        "favor" => favor(world),
        "penance" => {
            run(world, Command::DoPenance);
        }
        "texts" => texts(world),
        "read" => read(world, rest),
        "study-text" => study_text(world, rest),
        "scholar" => scholar(world, rest),
        "adhere" => with_beyond(world, rest, |beyond| Command::Adhere { beyond }),
        "profane" => with_beyond(world, rest, |beyond| Command::PerformProfaneRite { beyond }),
        "renounce" => {
            run(world, Command::Renounce);
        }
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
        "rite" => rite(world, rest),
        "skill" => skill(world, rest),
        "study" => study(world, rest),
        "watch" => watch(world, rest),
        "company" => company(world, rest),
        "evening" => evening(world, rest),
        "camped" => standing_camp(world, rest),
        "captives" => captives(world, rest),
        "dead" => dead(world, rest),
        "pack" => {
            run(world, Command::PackUp);
        }
        "wait" => wait(world, rest),
        "step" => {
            run(world, Command::Step);
        }
        "mode" | "time" => set_mode(world, rest),
        "travel" => set_travel_mode(world, rest),
        "uncaravan" => {
            run(world, Command::LeaveCaravan);
        }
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
        "unmark" => unmark(world, rest),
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
        _ if trade_line(world, line) => {}
        other => println!("Unknown command \"{other}\". Type help for the list."),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/world");

    /// A file of the test's own, removed when it is done.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str, text: &str) -> Scratch {
            let file = env::temp_dir().join(format!("varif-cli-{}-{name}", process::id()));
            fs::write(&file, text).unwrap();
            Scratch(file)
        }

        fn path(&self) -> &str {
            self.0.to_str().unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_file(&self.0).ok();
        }
    }

    #[test]
    fn a_saved_game_loads_as_it_was_maps_and_all() {
        let mut played = load_data(DATA);
        played.apply(Command::Wait { hours: 5 }).unwrap();
        let file = Scratch::new("saved.ron", &played.to_ron().unwrap());

        let mut world = load_data(DATA);
        assert_ne!(world, played);
        load_save(&mut world, file.path(), DATA).unwrap();
        assert_eq!(world, played);
        assert!(!world.road_biomes.is_empty() && world.field_biomes.is_some());
    }

    #[test]
    fn a_bad_file_leaves_the_game_as_it_was() {
        let mut world = load_data(DATA);
        world.apply(Command::Wait { hours: 5 }).unwrap();
        let before = world.clone();
        let broken = Scratch::new("broken.ron", "(date: ");
        for file in [broken.path(), "/no/such/save.ron"] {
            let error = load_save(&mut world, file, DATA).unwrap_err();
            assert!(!error.is_empty());
            assert_eq!(world, before);
        }
    }

    /// Goods are bought and sold by any of their names, in a conversation
    /// too, and a wrong name changes nothing.
    #[test]
    fn goods_are_bought_and_sold_by_name() {
        let mut world = load_data(DATA);
        world.hour = 10;
        let syla = world.person_by_key("syla").unwrap();
        varif_core::sandbox::stand_before(&mut world, syla);
        let carried = |world: &World| {
            let pack = world.party_pack();
            pack.iter()
                .find(|line| line.name == "Metal Bar")
                .map_or(0, |line| line.count)
        };
        let player = world.player_id().unwrap();
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        let supply = varif_core::ItemType::Copper;
        sheet.carry(varif_core::Item::supply(supply, 500));

        assert!(trade_line(&mut world, "buy 2 bar of METAL"));
        assert_eq!(carried(&world), 2);
        assert!(run(&mut world, Command::Interact { person: syla }));
        answer_in_conversation(&mut world, syla, "sell Metal Bar");
        assert_eq!(carried(&world), 1);
        assert_eq!(world.conversation, Some(syla));
        let before = world.clone();
        answer_in_conversation(&mut world, syla, "buy 2 moonbeams");
        assert_eq!(world, before);
        assert!(!trade_line(&mut world, "look"));
    }
}
