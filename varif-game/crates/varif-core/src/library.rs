//! Texts, and level 7 of a tongue (levelling, step R9).
//!
//! A text is written in passes, in Casimir's words from the Design Bible: a
//! first English pass, a foreign one, a gloss of the foreign one word for
//! word, and for some a scholarly pass. What the player reads follows how
//! well they hold its tongue ([`Text::read`]): below Proficient, the foreign
//! pass with the words they have learned turned into English, and the first
//! English pass from there on. Which words come first is the same for every
//! text of a tongue, so a word learned is learned everywhere.
//!
//! A Scholar can study a text they hold. That opens its scholarly pass and
//! gives the Divine Insight in it.
//!
//! Becoming a Scholar takes a teacher, an old text and a task: all three for
//! Yhlgori, the tongue of the litany, and any two for the others
//! ([`World::scholar_steps`]). The task for Yhlgori is speaking the reversal
//! of the litany in earnest. Others come from talks and quests
//! ([`crate::dialogue::Action::ScholarTask`]).
//!
//! The texts are in `data/texts.ron`, and every one there is a stand-in for
//! Casimir to write.

use crate::character::Tongue;
use crate::combat::{CombatEvent, RiteHalf};
use crate::command::{CommandError, Event};
use crate::favor::{beyond_book, FORSAKEN};
use crate::ids::PersonId;
use crate::rng::{derive, roll_chance, DOMAIN_WORDS};
use crate::tongues::{FLUENT, SCHOLAR};
use crate::world::World;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// Its file in the data folder.
pub const TEXTS_FILE: &str = "texts.ron";
/// How long a Scholar studies one text, in hours. PLACEHOLDER.
pub const TEXT_HOURS: u32 = 8;
/// How long the last lesson takes that makes someone a Scholar, in hours.
/// PLACEHOLDER.
pub const SCHOLAR_HOURS: u32 = 8;
/// Hundredths of its tongue a text found with its translation teaches, once.
/// PLACEHOLDER.
pub const TRANSLATION_TEACHES: u32 = 3;
/// The attitude at which a Scholar who does not follow the player will teach
/// them. PLACEHOLDER: as for a Kraiark and the litany.
pub const SCHOLAR_ATTITUDE: u32 = 71;

/// A text in `data/texts.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Text {
    pub key: String,
    /// Blank until Casimir names it.
    pub name: String,
    pub tongue: Tongue,
    /// An old text counts toward level 7 of its tongue.
    #[serde(default)]
    pub old: bool,
    /// Found with its translation, so that anyone can read it.
    #[serde(default)]
    pub translated: bool,
    /// The first English pass.
    pub english: String,
    /// The text in its own tongue.
    pub foreign: String,
    /// The foreign pass in English, word for word.
    pub gloss: String,
    /// The best translation. Blank until Casimir writes it.
    #[serde(default, deserialize_with = "some")]
    pub scholarly: Option<String>,
    /// The Divine Insight its scholarly pass gives, by key.
    #[serde(default, deserialize_with = "some")]
    pub insight: Option<String>,
}

/// Lets the data write a value that may be left out without `Some(...)`.
fn some<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    String::deserialize(from).map(Some)
}

/// Which text, as its place in the book. Not for saves, which keep the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextId(pub usize);

/// The whole of `data/texts.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TextBook {
    pub texts: Vec<Text>,
}

impl TextBook {
    /// Reads and checks a book.
    pub fn parse(ron: &str) -> Result<TextBook, String> {
        let book: TextBook = ron::from_str(ron).map_err(|error| error.to_string())?;
        book.check()?;
        Ok(book)
    }

    pub fn text(&self, key: &str) -> Option<&Text> {
        self.texts.iter().find(|text| text.key == key)
    }

    pub fn get(&self, id: TextId) -> Option<&Text> {
        self.texts.get(id.0)
    }

    /// The first thing wrong with the book.
    pub fn check(&self) -> Result<(), String> {
        let mut keys = BTreeSet::new();
        for text in &self.texts {
            let key = &text.key;
            if key.trim().is_empty() || !keys.insert(key) {
                return Err(format!("the text key \"{key}\" is blank or used twice"));
            }
            let words = |pass: &str| pass.split_whitespace().count();
            let (foreign, gloss) = (words(&text.foreign), words(&text.gloss));
            if foreign == 0 || text.english.trim().is_empty() {
                return Err(format!("the text \"{key}\" has a blank pass"));
            }
            if foreign != gloss {
                return Err(format!(
                    "the text \"{key}\" has {foreign} foreign words and {gloss} in its gloss"
                ));
            }
            if let Some(insight) = &text.insight {
                if text.scholarly.is_none() {
                    return Err(format!(
                        "the text \"{key}\" has an Insight and no scholarly pass"
                    ));
                }
                if beyond_book().insight(insight).is_none() {
                    return Err(format!(
                        "the text \"{key}\" gives no known Insight: \"{insight}\""
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The texts of the game, built into the program.
pub fn text_book() -> &'static TextBook {
    static BOOK: OnceLock<TextBook> = OnceLock::new();
    BOOK.get_or_init(|| {
        TextBook::parse(include_str!("../../../data/texts.ron"))
            .expect("data/texts.ron is checked by the tests")
    })
}

/// Whether someone with `learned` hundredths of `tongue` knows `word` of it.
/// Case and the marks around a word make no difference.
fn knows_word(tongue: Tongue, learned: u32, word: &str) -> bool {
    let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
    let mut fields = vec![tongue as u64];
    fields.extend(bare.chars().flat_map(char::to_lowercase).map(u64::from));
    // The same in every game: a word is no harder in another one.
    roll_chance(derive(0, DOMAIN_WORDS, &fields), learned)
}

impl Text {
    /// What it is called: "a text in Yhlgori" until it has a name.
    pub fn title(&self) -> String {
        match self.name.trim() {
            "" => format!("a text in {}", self.tongue.name()),
            name => name.to_string(),
        }
    }

    /// The foreign pass with the words in English that someone with
    /// `learned` hundredths of the tongue knows.
    pub fn as_known(&self, learned: u32) -> String {
        let words = self.foreign.split_whitespace();
        let read: Vec<&str> = words
            .zip(self.gloss.split_whitespace())
            .map(|(word, meaning)| {
                if knows_word(self.tongue, learned, word) {
                    meaning
                } else {
                    word
                }
            })
            .collect();
        read.join(" ")
    }

    /// What someone with `learned` hundredths of its tongue reads: the first
    /// English pass when they are fluent or it came with its translation.
    pub fn read(&self, learned: u32) -> String {
        if self.translated || crate::tongues::level_of(learned) >= FLUENT {
            self.english.clone()
        } else {
            self.as_known(learned)
        }
    }
}

/// The texts the player holds, and what they have made of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    /// The texts held, by key.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub held: BTreeSet<String>,
    /// Those whose scholarly pass is open.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub studied: BTreeSet<String>,
    /// The tongues whose task is done.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tasks: BTreeSet<Tongue>,
}

impl Library {
    pub fn is_empty(&self) -> bool {
        *self == Library::default()
    }

    /// The texts held, in the order of the book.
    pub fn texts(&self) -> impl Iterator<Item = (TextId, &'static Text)> + '_ {
        let texts = text_book().texts.iter().enumerate();
        texts
            .filter(|(_, text)| self.held.contains(&text.key))
            .map(|(i, text)| (TextId(i), text))
    }
}

/// How near the player is to being a Scholar of a tongue, here and now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScholarSteps {
    /// A Scholar here who would teach them.
    pub teacher: Option<PersonId>,
    /// They hold an old text in it.
    pub text: bool,
    /// They have used it for something that matters.
    pub task: bool,
    /// How many of the three the tongue asks for.
    pub needed: usize,
}

impl ScholarSteps {
    pub fn met(&self) -> usize {
        [self.teacher.is_some(), self.text, self.task]
            .into_iter()
            .filter(|met| *met)
            .count()
    }

    pub fn ready(&self) -> bool {
        self.met() >= self.needed
    }
}

/// How many of teacher, text and task level 7 of `tongue` asks for.
pub fn scholar_needs(tongue: Tongue) -> usize {
    match tongue {
        Tongue::Yhlgori => 3,
        _ => 2,
    }
}

impl World {
    /// Whether the party is between places and has not camped, with no time
    /// to sit down.
    fn on_the_way(&self) -> bool {
        (self.journey.is_some() || self.off_road.is_some()) && !self.camped
    }

    /// The hundredths of `tongue` the player has.
    fn player_learned(&self, tongue: Tongue) -> u32 {
        let sheet = self.player().and_then(|player| player.sheet.as_ref());
        sheet.map_or(0, |sheet| sheet.tongue_learned(tongue))
    }

    /// The level the player holds `tongue` at.
    fn player_level(&self, tongue: Tongue) -> u32 {
        let sheet = self.player().and_then(|player| player.sheet.as_ref());
        sheet.map_or(0, |sheet| sheet.tongue_level(tongue))
    }

    /// A text the player holds, as they read it now.
    pub fn read_text(&self, text: &Text) -> String {
        text.read(self.player_learned(text.tongue))
    }

    /// The player finds a text. One that came with its translation teaches a
    /// little of its tongue.
    pub(crate) fn find_text(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let text = text_book()
            .text(key)
            .ok_or_else(|| CommandError::UnknownText(key.to_string()))?;
        if !self.library.held.insert(text.key.clone()) {
            return Ok(Vec::new());
        }
        let mut events = vec![Event::TextFound {
            text: text.key.clone(),
        }];
        if let Some(player) = self.player_id().filter(|_| text.translated) {
            events.extend(self.teach(player, text.tongue, TRANSLATION_TEACHES));
        }
        Ok(events)
    }

    /// Whether the player could study `text` now: a Scholar of its tongue
    /// who holds it, with something in it they have not found. An Insight
    /// lost on a Beyond that had forsaken them is still there after penance.
    pub fn can_study_text(&self, text: &Text) -> bool {
        if self.on_the_way()
            || !self.library.held.contains(&text.key)
            || text.scholarly.is_none()
            || self.player_level(text.tongue) < SCHOLAR
        {
            return false;
        }
        let insight = text.insight.as_deref();
        let insight = insight.and_then(|key| beyond_book().insight(key));
        let missed = insight.is_some_and(|insight| {
            !self.favor.insights.contains(&insight.key)
                && self.favor.ordinary(insight.beyond) != FORSAKEN
        });
        missed || !self.library.studied.contains(&text.key)
    }

    /// See [`crate::Command::StudyText`].
    pub(crate) fn study_text(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let text = text_book()
            .text(key)
            .ok_or_else(|| CommandError::UnknownText(key.to_string()))?;
        if !self.can_study_text(text) {
            return Err(CommandError::CannotStudyText);
        }
        self.library.studied.insert(text.key.clone());
        let mut events = vec![Event::TextStudied {
            text: text.key.clone(),
        }];
        if let Some(insight) = &text.insight {
            events.extend(self.understand(insight)?);
        }
        Ok(events)
    }

    /// How near the player is to being a Scholar of `tongue`. `None` unless
    /// they are fluent in it and no more than that.
    pub fn scholar_steps(&self, tongue: Tongue) -> Option<ScholarSteps> {
        if self.player_level(tongue) != FLUENT {
            return None;
        }
        let text = self
            .library
            .texts()
            .any(|(_, text)| text.old && text.tongue == tongue);
        Some(ScholarSteps {
            teacher: self.scholar_here(tongue),
            text,
            task: self.library.tasks.contains(&tongue),
            needed: scholar_needs(tongue),
        })
    }

    /// A Scholar of `tongue` near the player who would teach them: one who
    /// travels with them, or thinks well enough of them.
    fn scholar_here(&self, tongue: Tongue) -> Option<PersonId> {
        let near = self.party_members().into_iter().chain(self.nearby_npcs());
        near.into_iter().find(|id| {
            let Some(person) = self.person(*id) else {
                return false;
            };
            let Some(sheet) = person.sheet.as_ref() else {
                return false;
            };
            let willing = person.in_party
                || sheet
                    .role
                    .attitude()
                    .is_some_and(|attitude| attitude >= SCHOLAR_ATTITUDE);
            willing
                && !person.is_player()
                && !person.dead
                && person.captive.is_none()
                && sheet.tongue_level(tongue) >= SCHOLAR
        })
    }

    /// Whether the player has here and now what level 7 of `tongue` asks
    /// for.
    pub fn can_become_scholar(&self, tongue: Tongue) -> bool {
        let steps = self.scholar_steps(tongue);
        !self.on_the_way() && steps.is_some_and(|steps| steps.ready())
    }

    /// See [`crate::Command::BecomeScholar`]. It is the day's lesson.
    pub(crate) fn become_scholar(&mut self, tongue: Tongue) -> Result<Vec<Event>, CommandError> {
        if !self.can_become_scholar(tongue) {
            return Err(CommandError::NotYetScholar(tongue));
        }
        let today = self.date;
        let player = self
            .player_id()
            .ok_or(CommandError::NotYetScholar(tongue))?;
        let Some(sheet) = self.people[player.index()].sheet.as_mut() else {
            return Err(CommandError::NotYetScholar(tongue));
        };
        if sheet.studied_on == Some(today) {
            return Err(CommandError::AlreadyStudied);
        }
        sheet.studied_on = Some(today);
        sheet.set_tongue_level(tongue, SCHOLAR);
        Ok(vec![Event::BecameScholar {
            person: player,
            tongue,
        }])
    }

    /// The player has used `tongue` for something that matters.
    pub(crate) fn do_scholar_task(&mut self, tongue: Tongue) -> Option<Event> {
        let new = self.library.tasks.insert(tongue);
        new.then_some(Event::ScholarTaskDone { tongue })
    }

    /// `speaker` spoke the reversal of the litany correctly at a spirit. That
    /// is the task of Yhlgori, for a player fluent in it.
    pub(crate) fn spoke_in_earnest(&mut self, speaker: PersonId) -> Option<Event> {
        let fluent = self.player_level(Tongue::Yhlgori) >= FLUENT;
        if self.player_id() != Some(speaker) || !fluent {
            return None;
        }
        self.do_scholar_task(Tongue::Yhlgori)
    }

    /// The same, for the rites of a round just fought.
    pub(crate) fn rites_in_earnest(&mut self, round: &[CombatEvent]) -> Option<Event> {
        let active = self.fight.as_ref()?;
        let speaker = round.iter().find_map(|event| match event {
            CombatEvent::RiteResolved {
                actor,
                target,
                half: RiteHalf::Reversal,
                correct: true,
            } => {
                let id = active.mob_of(*target)?;
                crate::mob::mob(id).filter(|def| def.spirit.is_some())?;
                let speaker = active.person_of(*actor)?;
                (self.player_id() == Some(speaker)).then_some(speaker)
            }
            _ => None,
        })?;
        self.spoke_in_earnest(speaker)
    }
}
