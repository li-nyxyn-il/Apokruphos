//! The nights after one of the company dies (Companions and the Camp, step
//! T11).
//!
//! - **The first evening** is about them and nothing else. The others speak
//!   in turn at the fire, whoever is left, so this talk is not in the pool
//!   of [`crate::talks`] but put together from what each has to say of the
//!   dead (`data/mourning.ron`). It is held like any other talk, at
//!   `camp:mourn:<who>/<node>`, and told once.
//! - **Their seat** by the fire stays empty for [`SEAT_EMPTY_DAYS`]
//!   ([`World::empty_seats`]).
//!
//! Someone the player killed is not remembered at the player's fire.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::calendar::MINUTES_PER_DAY;
use crate::dialogue::{Choice, Condition, Node};
use crate::ids::PersonId;
use crate::talks::{Manner, Talk};
use crate::world::{Person, World};

/// The words of mourning, in the data folder.
pub const MOURNING_FILE: &str = "mourning.ron";
/// What the key of such a talk begins with, before that of the dead.
const MOURN: &str = "mourn:";
/// What stands for the name of the dead in the words.
const NAME: &str = "{name}";
/// How long their place by the fire is left to them.
pub const SEAT_EMPTY_DAYS: u32 = 3;
/// The most who speak on one evening. PLACEHOLDER.
const MOST_SPEAKERS: usize = 6;

/// What one companion says of the dead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub by: String,
    /// Who it is about. Without it, of anyone they have nothing more
    /// particular to say of.
    #[serde(default)]
    pub of: Option<String>,
    pub says: String,
}

/// The whole of `data/mourning.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MourningWords {
    /// What the company calls someone, where that is not their whole name.
    pub names: BTreeMap<String, String>,
    pub words: Vec<Word>,
    /// For those with no words of their own, one each in turn.
    pub anyone: Vec<String>,
    /// The player's way on to the next who speaks.
    pub listen: String,
    /// The player's ways to end it.
    pub ends: Vec<String>,
    /// Said last, while the body lies unburied close by.
    pub bury: String,
    pub bury_answers: Vec<String>,
}

/// The game's words of mourning.
pub fn mourning_words() -> &'static MourningWords {
    static WORDS: OnceLock<MourningWords> = OnceLock::new();
    WORDS.get_or_init(|| {
        MourningWords::parse(include_str!("../../../data/mourning.ron"))
            .expect("data/mourning.ron is checked by the tests")
    })
}

impl MourningWords {
    pub fn parse(text: &str) -> Result<MourningWords, String> {
        ron::from_str(text).map_err(|error| error.to_string())
    }

    /// Everything wrong with the words, in `world`.
    pub fn problems(&self, world: &World) -> Vec<String> {
        let mut problems = Vec::new();
        let named = self.words.iter().map(|word| &word.by);
        let of = self.words.iter().filter_map(|word| word.of.as_ref());
        for key in self.names.keys().chain(named).chain(of) {
            if world.person_by_key(key).is_none() {
                problems.push(format!("there is no \"{key}\""));
            }
        }
        for (n, word) in self.words.iter().enumerate() {
            let same = |other: &Word| other.by == word.by && other.of == word.of;
            if self.words[..n].iter().any(same) {
                let of = word.of.as_deref().unwrap_or("anyone");
                problems.push(format!("\"{}\" speaks twice of {of}", word.by));
            }
        }
        let lines = self.words.iter().map(|word| &word.says);
        let lines = lines.chain(&self.anyone).chain(&self.ends);
        let lines = lines.chain(&self.bury_answers);
        let mut lines = lines.chain([&self.listen, &self.bury]);
        if lines.any(|line| line.trim().is_empty()) {
            problems.push("a line is empty".to_string());
        }
        for (what, none) in [
            ("anyone", self.anyone.is_empty()),
            ("ends", self.ends.is_empty()),
            ("bury_answers", self.bury_answers.is_empty()),
        ] {
            if none {
                problems.push(format!("\"{what}\" has no lines"));
            }
        }
        problems
    }

    fn name<'a>(&'a self, dead: &'a Person) -> &'a str {
        self.names.get(&dead.key).unwrap_or(&dead.name)
    }

    /// What `by` says of `of`, and whether it is of them in particular.
    fn word(&self, by: &str, of: &str) -> Option<(bool, &str)> {
        let theirs = self.words.iter().filter(|word| word.by == by);
        let (own, any): (Vec<_>, Vec<_>) = theirs
            .filter(|word| word.of.as_deref().is_none_or(|who| who == of))
            .partition(|word| word.of.is_some());
        let first = own.first().map(|word| (true, word.says.as_str()));
        first.or_else(|| any.first().map(|word| (false, word.says.as_str())))
    }
}

fn answers(texts: &[String], name: &str) -> Vec<Choice> {
    let choice = |text: &String| Choice {
        text: text.replace(NAME, name),
        when: Condition::Always,
        actions: Vec::new(),
        next: None,
    };
    texts.iter().map(choice).collect()
}

impl World {
    /// One of the company died, by another hand than the player's.
    pub(crate) fn lose(&mut self, id: PersonId) {
        self.lost.insert(id, self.absolute_minute());
    }

    /// Those lost in the last few days, the first of them first.
    fn lately_lost(&self) -> Vec<PersonId> {
        let span = u64::from(SEAT_EMPTY_DAYS) * u64::from(MINUTES_PER_DAY);
        let now = self.absolute_minute();
        let mut gone: Vec<(u64, PersonId)> = self
            .lost
            .iter()
            .filter(|&(id, at)| now < at + span && self.person(*id).is_some_and(|p| p.dead))
            .map(|(id, at)| (*at, *id))
            .collect();
        gone.sort_unstable();
        gone.into_iter().map(|(_, id)| id).collect()
    }

    /// Those whose place by the fire is left to them.
    pub(crate) fn seats_left_empty(&self) -> Vec<PersonId> {
        self.lately_lost()
    }

    /// Who the evening is about, when it is about one of the dead.
    pub fn mourned_tonight(&self) -> Option<PersonId> {
        self.mourning().map(|(dead, _)| dead)
    }

    /// The talk about them.
    pub(crate) fn mourning(&self) -> Option<(PersonId, Talk)> {
        self.lately_lost().into_iter().find_map(|dead| {
            let key = format!("{MOURN}{}", self.person(dead)?.key);
            let talk = self.mourning_talk(&key)?;
            (!self.talks_told.contains(&key)).then_some((dead, talk))
        })
    }

    /// The talk with this key, as those who are here now would hold it.
    /// `None` when nobody can speak, or it is not such a key.
    pub(crate) fn mourning_talk(&self, key: &str) -> Option<Talk> {
        let id = self.person_by_key(key.strip_prefix(MOURN)?)?;
        let dead = self.person(id).filter(|person| person.dead)?;
        let words = mourning_words();
        let name = words.name(dead);
        let mut anyone = words.anyone.iter();
        let mut said: Vec<(bool, &str, &str)> = self
            .party_members()
            .into_iter()
            .filter(|&id| Some(id) != self.player_id())
            .filter(|&id| self.standing(id).is_some() && self.understanding(id).can_talk())
            .filter_map(|id| {
                let by = self.person(id)?.key.as_str();
                let own = words.word(by, &dead.key);
                let (close, says) = own.or_else(|| Some((false, anyone.next()?.as_str())))?;
                Some((close, by, says))
            })
            .collect();
        // Whoever knew them best speaks last, and is never crowded out.
        said.sort_by_key(|&(close, ..)| close);
        said.drain(..said.len().saturating_sub(MOST_SPEAKERS));
        let &(_, last, _) = said.last()?;
        let lies_here = |body: &crate::burial::Body| body.person == id && !body.urn;
        let unburied = self.dead_here().iter().any(lies_here);

        let mut lines: Vec<(&str, &str)> = said.iter().map(|&(_, by, says)| (by, says)).collect();
        if unburied {
            lines.push((last, &words.bury));
        }
        let ends = if unburied {
            &words.bury_answers
        } else {
            &words.ends
        };
        let count = lines.len();
        let nodes = lines.into_iter().enumerate().map(|(n, (by, says))| {
            let mut choices = answers(std::slice::from_ref(&words.listen), name);
            if n + 1 < count {
                choices[0].next = Some((n + 1).to_string());
            } else {
                choices = answers(ends, name);
            }
            Node {
                key: n.to_string(),
                line: says.replace(NAME, name),
                sprite: None,
                choices,
                hub: false,
                by: Some(by.to_string()),
            }
        });
        Some(Talk {
            key: key.to_string(),
            manner: Manner::Listen,
            with: said.iter().map(|&(_, by, _)| by.to_string()).collect(),
            when: Condition::Always,
            pressing: true,
            again: false,
            nodes: nodes.collect(),
        })
    }
}
