//! The quest journal: what the player may read about their quests.
//!
//! [`World::journal()`] puts together each quest's file ([`QuestDef`]) and
//! where it stands ([`QuestState`]). It only reads, and it never gives away
//! what the player has not been told: an unrevealed quest is left out, and
//! so is a hidden objective that is not done.
//!
//! The dated entries of [`World::journal`](field@World::journal), the diary,
//! are another thing: those hold every line written, quest or not.

use crate::calendar::{Date, DAYS_PER_YEAR, MINUTES_PER_DAY};
use crate::quest::{Outcome, QuestDef, QuestState};
use crate::world::World;

/// One quest, as the journal shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalQuest {
    /// The quest's key.
    pub key: String,
    pub title: String,
    /// The quest file's one or two sentences. May be blank.
    pub summary: String,
    /// How it ended. `None` while it is open.
    pub outcome: Option<Outcome>,
    /// The journal line of each stage visited, oldest first. A stage with a
    /// blank line has none.
    pub lines: Vec<JournalLine>,
    /// What to do now, when the stage says. `None` once the quest is over.
    pub objective: Option<String>,
    /// The current stage's objectives, in file order. Empty once the quest
    /// is over.
    pub objectives: Vec<JournalObjective>,
}

/// What was written on entering a stage, and the day it was entered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalLine {
    pub date: Date,
    pub text: String,
}

/// One objective of the current stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalObjective {
    pub text: String,
    pub done: bool,
    /// The quest can go on without it.
    pub optional: bool,
}

impl World {
    /// The quests the player knows of: open ones first, then finished ones,
    /// each with the one that moved last at the top. Quests that moved in
    /// the same minute keep the order of the quest files.
    pub fn journal(&self) -> Vec<JournalQuest> {
        let mut known: Vec<(&QuestDef, &QuestState)> = self
            .quests
            .iter()
            .filter_map(|quest| Some((quest, self.quest_state(&quest.key)?)))
            .filter(|(_, state)| state.known)
            .collect();
        known.sort_by_key(|(_, state)| {
            let moved = state.path.last().map_or(state.started, |(_, at)| *at);
            (state.is_over(), std::cmp::Reverse(moved))
        });
        known
            .into_iter()
            .map(|(quest, state)| read(quest, state))
            .collect()
    }
}

/// The journal's page on one quest.
fn read(quest: &QuestDef, state: &QuestState) -> JournalQuest {
    // A stage the file no longer has (an old save) is passed over.
    let lines = state
        .path
        .iter()
        .filter_map(|(stage, at)| Some((quest.stage(stage)?.journal.trim(), *at)))
        .filter(|(text, _)| !text.is_empty())
        .map(|(text, at)| JournalLine {
            date: date_at(at),
            text: text.to_string(),
        })
        .collect();
    let stage = quest.stage(&state.stage).filter(|_| !state.is_over());
    let objective = stage
        .map(|stage| stage.objective.trim())
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let objectives = stage
        .into_iter()
        .flat_map(|stage| &stage.objectives)
        .map(|objective| (objective, state.objectives.contains(&objective.key)))
        .filter(|(objective, done)| {
            !objective.text.trim().is_empty() && (*done || !objective.hidden)
        })
        .map(|(objective, done)| JournalObjective {
            text: objective.text.trim().to_string(),
            done,
            optional: objective.optional,
        })
        .collect();
    JournalQuest {
        key: quest.key.clone(),
        title: quest.name.clone(),
        summary: quest.summary.trim().to_string(),
        outcome: state.outcome.clone(),
        lines,
        objective,
        objectives,
    }
}

/// The day a minute counted from the start of the calendar falls on
/// ([`World::absolute_minute`], the inverse of [`crate::quest::minutes_at`]).
fn date_at(minute: u64) -> Date {
    let days = minute / u64::from(MINUTES_PER_DAY);
    let year = days / u64::from(DAYS_PER_YEAR);
    let day_of_year = days % u64::from(DAYS_PER_YEAR);
    Date {
        year: u32::try_from(year).unwrap_or(u32::MAX),
        day_of_year: day_of_year as u32,
    }
}
