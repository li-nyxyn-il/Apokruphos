//! The commands for the map, places, walking, reveals, crossings and who is near.

use super::*;

pub(crate) fn map(world: &World) {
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
pub(crate) fn add_place(world: &mut World, rest: &str) {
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
pub(crate) fn walk(world: &mut World, rest: &str) {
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

/// Handles "reveal crossing <key>", "reveal area <x> <y> <x> <y>" and
/// "reveal mark <key> <x> <y> <name>".
pub(crate) fn reveal(world: &mut World, rest: &str) {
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
        Some("mark") => {
            let key = words.next();
            let x = words.next().and_then(|word| word.parse().ok());
            let y = words.next().and_then(|word| word.parse().ok());
            let (Some(key), Some(x), Some(y)) = (key, x, y) else {
                println!("Usage: reveal mark <key> <x> <y> <name>");
                return;
            };
            Knowledge::Mark(MapMark {
                key: key.to_string(),
                name: words.collect::<Vec<_>>().join(" "),
                at: MarkedSpot::Map(MapCell::new(x, y)),
            })
        }
        _ => {
            println!(
                "Usage: reveal crossing <key>, reveal area <x> <y> <x> <y>, \
                 or reveal mark <key> <x> <y> <name>"
            );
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

/// Handles "unmark <key>".
pub(crate) fn unmark(world: &mut World, rest: &str) {
    run(
        world,
        Command::Unmark {
            key: rest.to_string(),
        },
    );
}

/// Handles "crossings".
pub(crate) fn crossings(world: &World) {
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
pub(crate) fn set_crossing(world: &mut World, rest: &str) {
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
pub(crate) fn known(world: &World) {
    let crossings: Vec<&str> = world.known.crossings.iter().map(String::as_str).collect();
    if crossings.is_empty() {
        println!("The player knows no crossing.");
    } else {
        println!("Known crossings: {}.", crossings.join(", "));
    }
    println!("Map cells explored: {}.", world.known.explored.len());
    for mark in world.known.marks.values() {
        let cell = mark.at.cell().map_cell();
        println!(
            "Marked: {} [{}] at map cell {}, {}.",
            mark.name, mark.key, cell.x, cell.y
        );
    }
}

/// Lists the NPCs at the spot the player stands, numbered for `interact`.
pub(crate) fn nearby(world: &World) {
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
