//! The Pylgrym's own page (levelling, step R8): level and skills, tales and
//! how far they have got, standings with the nine, and tongues. It is worked
//! out here so that the 3D game's page and the command line say the same.
//!
//! It only reads the world. What a row offers to do is a [`PageAct`], which
//! names the command for it.

use crate::apokrupha::RITE_HOURS;
use crate::character::{Character, Tongue};
use crate::command::Command;
use crate::deeds::step_cost;
use crate::favor::{standing_name, Beyond, FORSAKEN};
use crate::mythos::{mythos_name, Mythos, Tale};
use crate::skills::{Skill, SkillLock, MAX_RANK};
use crate::tongues::{hundredths_at, level_name, FLUENT};
use crate::world::World;

/// How many places a tale names before it only counts them. PLACEHOLDER.
const PLACES_NAMED: usize = 4;

/// One part of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageSection {
    pub title: &'static str,
    /// The lines under the title, before any row.
    pub about: Vec<String>,
    pub rows: Vec<PageRow>,
}

/// One thing in a section: a skill, a tale, a Beyond or a tongue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageRow {
    pub name: String,
    /// Where it stands: "2 of 5", "Noticed", "Broken (3)".
    pub value: String,
    /// More about it. Blank when there is nothing to say.
    pub note: String,
    /// What the player can do about it here and now.
    pub acts: Vec<PageAct>,
}

/// Something the page has a button for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageAct {
    /// Spend a point on a skill.
    Raise(Skill),
    /// Adhere to an Apokruphal teaching.
    Adhere(Beyond),
    /// Perform a profane rite.
    Rite(Beyond),
    /// Renounce a teaching at its krypt.
    Renounce(Beyond),
}

impl PageAct {
    /// What its button says.
    pub fn label(self) -> &'static str {
        match self {
            PageAct::Raise(_) => "Raise",
            PageAct::Adhere(_) => "Adhere",
            PageAct::Rite(_) => "Profane rite",
            PageAct::Renounce(_) => "Renounce",
        }
    }

    pub fn command(self) -> Command {
        match self {
            PageAct::Raise(skill) => Command::RaiseSkill { skill },
            PageAct::Adhere(beyond) => Command::Adhere { beyond },
            PageAct::Rite(beyond) => Command::PerformProfaneRite { beyond },
            PageAct::Renounce(_) => Command::Renounce,
        }
    }
}

/// "1 deed", "3 deeds".
fn count(number: u32, one: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        _ => format!("{number} {one}s"),
    }
}

/// "Known, honoured", or only "Known" when neither kind of tale weighs more.
pub fn mythos_words(mythos: Mythos) -> String {
    let name = mythos_name(mythos.level);
    match mythos.tone {
        Some(tone) => format!("{name}, {}", tone.name()),
        None => name.to_string(),
    }
}

fn skills(sheet: &Character) -> PageSection {
    let mut about = vec![format!("Level {}", sheet.level)];
    let done = sheet.deeds_in_hand();
    about.push(match step_cost(sheet.level) {
        None => "There is no higher level.".to_string(),
        Some(cost) if done >= cost => {
            format!("Sleep a night to reach level {}.", sheet.level + 1)
        }
        Some(cost) => format!(
            "{} to reach level {}.",
            count(cost - done, "more deed"),
            sheet.level + 1
        ),
    });
    about.push(match sheet.skill_points() {
        0 => "No points to spend. Each level brings one.".to_string(),
        points => format!("{} to spend.", count(points, "point")),
    });
    let rows = Skill::ALL.map(|skill| {
        let rank = sheet.skill(skill);
        let raise = sheet.can_raise(skill);
        let mut note = format!("Each rank: {}.", skill.note());
        if let Err(SkillLock::TooLow { opens_at }) = raise {
            note.push_str(&format!(" Rank {} opens at level {opens_at}.", rank + 1));
        }
        PageRow {
            name: skill.name().to_string(),
            value: format!("{rank} of {MAX_RANK}"),
            note,
            acts: raise
                .is_ok()
                .then_some(PageAct::Raise(skill))
                .into_iter()
                .collect(),
        }
    });
    PageSection {
        title: "Level and skills",
        about,
        rows: rows.into(),
    }
}

fn tongues(sheet: &Character) -> PageSection {
    let known = |tongue: &Tongue| sheet.tongue_learned(*tongue) > 0;
    let rows = Tongue::ALL.into_iter().filter(known).map(|tongue| {
        let level = sheet.tongue_level(tongue);
        let next = hundredths_at((level + 1).min(FLUENT));
        let more = next.saturating_sub(sheet.tongue_learned(tongue));
        // Only what the other tongue gives: a lesson starts from nothing.
        let lent = sheet.studied_level(tongue) < level;
        let note = match tongue.linked() {
            Some(other) if lent => format!("From knowing {}.", other.name()),
            _ if level < FLUENT => {
                format!("{more} hundredths short of {}.", level_name(level + 1))
            }
            _ => String::new(),
        };
        PageRow {
            name: tongue.name().to_string(),
            value: format!("{} ({level})", level_name(level)),
            note,
            acts: Vec::new(),
        }
    });
    let rows: Vec<PageRow> = rows.collect();
    let about = if rows.is_empty() {
        "You have learned no tongue yet.".to_string()
    } else {
        "You need level 3 to hold a talk.".to_string()
    };
    PageSection {
        title: "Tongues",
        about: vec![about],
        rows,
    }
}

impl World {
    /// The whole page, top to bottom. Empty when there is no player.
    pub fn pylgrym_page(&self) -> Vec<PageSection> {
        let Some(sheet) = self.player().and_then(|player| player.sheet.as_ref()) else {
            return Vec::new();
        };
        vec![
            skills(sheet),
            self.page_of_tales(),
            self.page_of_standings(),
            tongues(sheet),
        ]
    }

    fn page_of_tales(&self) -> PageSection {
        let mut about = vec![format!("In all: {}.", mythos_words(self.mythos()))];
        if self.journey.is_none() && self.off_road.is_none() {
            let here = mythos_words(self.mythos_at(self.party_at));
            about.push(format!("In {}: {here}.", self.place_name(self.party_at)));
        }
        if self.tales.is_empty() {
            about.push("Nobody tells any tale of you yet.".to_string());
        }
        // The latest first.
        let rows = self.tales.iter().rev().map(|tale| PageRow {
            name: format!("You {}.", tale.text),
            value: tale.tone.name().to_string(),
            note: format!("{}. {}", tale.on, self.heard_in(tale)),
            acts: Vec::new(),
        });
        PageSection {
            title: "Tales",
            about,
            rows: rows.collect(),
        }
    }

    /// Where a tale has got to, nearest first.
    fn heard_in(&self, tale: &Tale) -> String {
        let places = self.tale_heard_in(tale);
        let named = places.iter().take(PLACES_NAMED);
        let mut names: Vec<String> = named.map(|id| self.place_name(*id).to_string()).collect();
        let more = places.len() - names.len();
        if more > 0 {
            names.push(format!("{more} more"));
        }
        match names.split_last() {
            None => "Nobody has heard it yet.".to_string(),
            Some((only, [])) => format!("Told in {only}."),
            Some((last, rest)) => format!("Told in {} and {last}.", rest.join(", ")),
        }
    }

    fn page_of_standings(&self) -> PageSection {
        let rows = Beyond::ALL.map(|beyond| {
            let def = beyond.def();
            let standing = self.favor.standing(beyond);
            let gift = self.favor.gift(beyond);
            let mut note = format!("Of {}.", def.of);
            if gift > 0 {
                note.push_str(&format!(" {}", def.gift.replace("{}", &gift.to_string())));
            }
            if standing == FORSAKEN {
                let owed = self.favor.owed.get(&beyond).copied().unwrap_or(1);
                note.push_str(&match owed {
                    1 => " One penance is owed at their krypt.".to_string(),
                    _ => format!(" {owed} penances are owed at their krypt."),
                });
            }
            let acts = self.teaching_on_page(beyond, &mut note);
            PageRow {
                name: beyond.name().to_string(),
                value: standing_name(standing).to_string(),
                note,
                acts,
            }
        });
        PageSection {
            title: "The Beyonds",
            about: Vec::new(),
            rows: rows.into(),
        }
    }

    /// Adds to a Beyond's `note` what the player knows of its Apokruphal
    /// teaching, once they have found it, and gives what they can do.
    fn teaching_on_page(&self, beyond: Beyond, note: &mut String) -> Vec<PageAct> {
        if !self.favor.paths.contains_key(&beyond) {
            return Vec::new();
        }
        let name = beyond.teaching_name();
        if !self.favor.adheres(beyond) {
            note.push_str(&format!(
                " You have found {name}. Adhere to it, and nothing you do offends \
                 {}, but your standing begins again.",
                beyond.title()
            ));
            return vec![PageAct::Adhere(beyond)];
        }
        note.push_str(&format!(
            " You adhere to {name}. Set aside: {}.",
            standing_name(self.favor.ordinary(beyond))
        ));
        let mut acts = Vec::new();
        if self.profane_rite_here(beyond).is_some() {
            let near = match self.onlookers().len() {
                0 => "Nobody is near to see it.".to_string(),
                1 => format!("1 person is near: {}% to be seen.", self.chance_seen()),
                near => format!(
                    "{near} people are near: {}% to be seen.",
                    self.chance_seen()
                ),
            };
            note.push_str(&format!(" A profane rite takes {RITE_HOURS} hours. {near}"));
            acts.push(PageAct::Rite(beyond));
        }
        if self.renounce_here() == Some(beyond) {
            note.push_str(" You can renounce it here.");
            acts.push(PageAct::Renounce(beyond));
        }
        acts
    }
}
