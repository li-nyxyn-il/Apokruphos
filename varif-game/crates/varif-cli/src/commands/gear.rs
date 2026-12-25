//! The commands for the sheet, gear and trade.

use super::*;

pub(crate) fn sheet(world: &World) {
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

pub(crate) fn equip(world: &mut World, rest: &str) {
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

pub(crate) fn unequip(world: &mut World, rest: &str) {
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

pub(crate) fn drop_item(world: &mut World, rest: &str) {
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
pub(crate) fn merchant_here(world: &World) -> Option<PersonId> {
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
pub(crate) fn show_wares(world: &World, person: PersonId) {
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
pub(crate) fn trade_line(world: &mut World, line: &str) -> bool {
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
pub(crate) fn deal(world: &mut World, rest: &str, buying: bool) {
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
pub(crate) fn counted(rest: &str) -> (u32, &str) {
    rest.split_once(' ')
        .and_then(|(count, thing)| Some((count.parse().ok()?, thing.trim())))
        .unwrap_or((1, rest))
}
