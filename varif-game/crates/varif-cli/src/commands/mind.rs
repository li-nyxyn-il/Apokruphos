//! The commands for tales, the Pylgrym, favour, skills, study and texts.

use super::*;

/// Prints the player's tales, and what is known of them here.
pub(crate) fn tales(world: &World) {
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
pub(crate) fn pylgrym(world: &World) {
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
pub(crate) fn favor(world: &World) {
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
pub(crate) fn with_beyond(world: &mut World, name: &str, command: fn(Beyond) -> Command) {
    let named = |beyond: &Beyond| beyond.name().eq_ignore_ascii_case(name);
    match Beyond::ALL.into_iter().find(named) {
        Some(beyond) => {
            run(world, command(beyond));
        }
        None => println!("Which Beyond? favor lists the nine."),
    }
}

/// `skill` lists the player's skills, and `skill <name>` spends a point.
pub(crate) fn skill(world: &mut World, rest: &str) {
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
pub(crate) fn study(world: &mut World, rest: &str) {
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

pub(crate) fn tongue_named(name: &str) -> Option<Tongue> {
    let mut all = Tongue::ALL.into_iter();
    let found = all.find(|tongue| tongue.name().eq_ignore_ascii_case(name));
    if found.is_none() {
        println!("There is no tongue called \"{name}\".");
    }
    found
}

/// `scholar <tongue>`.
pub(crate) fn scholar(world: &mut World, rest: &str) {
    if let Some(tongue) = tongue_named(rest) {
        run(world, Command::BecomeScholar { tongue });
    }
}

/// `texts`: the texts the player holds, numbered from 1.
pub(crate) fn texts(world: &World) {
    if world.library.held.is_empty() {
        println!("You have found no text yet.");
    }
    for (i, (_, text)) in world.library.texts().enumerate() {
        println!("  {}. {}", i + 1, text.title());
    }
}

/// The text with this number in the list `texts` prints.
pub(crate) fn text_numbered(world: &World, rest: &str) -> Option<TextId> {
    let number = rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    let found = number.and_then(|n| world.library.texts().nth(n));
    if found.is_none() {
        println!("Which text? texts lists them by number.");
    }
    found.map(|(id, _)| id)
}

/// `read <number>`.
pub(crate) fn read(world: &World, rest: &str) {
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
pub(crate) fn study_text(world: &mut World, rest: &str) {
    let command = text_numbered(world, rest).and_then(|id| PageAct::StudyText(id).command());
    if let Some(command) = command {
        run(world, command);
    }
}
