//! Divine Favor (levelling, step R7): how the player stands with each of the
//! nine Beyonds, what offends them, and what they give.
//!
//! A standing goes from [`FORSAKEN`] to [`CHOSEN`] and starts at 0. A Divine
//! Insight raises one by 1, once each. A grave act lowers one by 1, and the
//! player is always warned first ([`World::conscience`]). Penance at the
//! Beyond's krypt ends being Forsaken. No Beyond's standing ever moves
//! another's.
//!
//! At Noticed the player has half of a Beyond's gift and at Favoured the
//! whole of it. The gifts are the player's own, not the party's. What each
//! is, what offends and the Insights are in `data/beyonds.ron`.
//!
//! Each Beyond also has an Apokruphal teaching, and while the player adheres
//! to it their standing is counted by that instead ([`crate::apokrupha`]).
//!
//! The game never says whether anyone is answering. Neither do these words.

use crate::apokrupha::{Path, Teaching};
use crate::command::{CommandError, Event};
use crate::dialogue::{Action, Choice, Condition, Node};
use crate::fatigue::Activity;
use crate::sun::is_daylight;
use crate::units::Terrain;
use crate::world::{SiteKind, World};
use crate::{WorldTime, MINUTES_PER_DAY};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// The lowest standing: no gift, and the krypt's rites are closed.
pub const FORSAKEN: i32 = -1;
/// The highest an ordinary Insight can raise a standing.
pub const FAVOURED: i32 = 2;
/// The highest standing, which only the story's own Insights reach.
pub const CHOSEN: i32 = 3;
/// How long penance takes, in hours. PLACEHOLDER.
pub const PENANCE_HOURS: u32 = 8;
/// The key of the act of killing someone who has yielded, the one grave act
/// the rules themselves see.
pub const KILL_THE_YIELDED: &str = "kill-the-yielded";
/// Where a talk waits while the player thinks about a grave act.
pub const DOUBT: &str = "<doubt>";

/// The Beyonds the Pylgrym can stand well or badly with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Beyond {
    Grymsiere,
    Phionyx,
    Drake,
    Khaska,
    Khodos,
    Jhaspyr,
    Ilys,
    Baldyro,
    Demios,
}

impl Beyond {
    pub const ALL: [Beyond; 9] = [
        Beyond::Grymsiere,
        Beyond::Phionyx,
        Beyond::Drake,
        Beyond::Khaska,
        Beyond::Khodos,
        Beyond::Jhaspyr,
        Beyond::Ilys,
        Beyond::Baldyro,
        Beyond::Demios,
    ];

    /// The bare name, as a krypt carries it: "Phionyx".
    pub fn name(self) -> &'static str {
        match self {
            Beyond::Grymsiere => "Grymsiere",
            Beyond::Phionyx => "Phionyx",
            Beyond::Drake => "Drake",
            Beyond::Khaska => "Khaska",
            Beyond::Khodos => "Khodos",
            Beyond::Jhaspyr => "Jhaspyr",
            Beyond::Ilys => "Ilys",
            Beyond::Baldyro => "Baldyro",
            Beyond::Demios => "Demios",
        }
    }

    /// The name inside a sentence: "the Phionyx".
    pub fn title(self) -> &'static str {
        match self {
            Beyond::Grymsiere => "the Grymsiere",
            Beyond::Phionyx => "the Phionyx",
            other => other.name(),
        }
    }

    /// What `data/beyonds.ron` says of it.
    pub fn def(self) -> &'static BeyondDef {
        let defs = &beyond_book().beyonds;
        defs.iter()
            .find(|def| def.beyond == self)
            .expect("the tests check that every Beyond is in data/beyonds.ron")
    }

    /// Its gift at `standing`, in the units of its own [`BeyondDef::gift`].
    pub fn gift_at(self, standing: i32) -> u32 {
        let whole = self.def().amount;
        match standing {
            ..=0 => 0,
            1 => whole / 2,
            _ => whole,
        }
    }
}

/// The word for a standing.
pub fn standing_name(standing: i32) -> &'static str {
    match standing {
        ..=-1 => "Forsaken",
        0 => "Unmarked",
        1 => "Noticed",
        2 => "Favoured",
        _ => "Chosen",
    }
}

/// An act that offends a Beyond.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GraveAct {
    /// Names it for a dialogue choice.
    pub key: String,
    /// What the player did, to follow "You".
    pub act: String,
    /// Said or thought before it is done.
    pub warning: String,
}

/// One Beyond in `data/beyonds.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct BeyondDef {
    pub beyond: Beyond,
    /// What it is the Beyond of.
    pub of: String,
    /// The whole gift. Even, so that half of it is a whole number.
    pub amount: u32,
    /// What the gift does, with `{}` for the number.
    pub gift: String,
    pub graves: Vec<GraveAct>,
    #[serde(rename = "apokrupha")]
    pub teaching: Teaching,
}

/// A Divine Insight: a short passage the player comes to understand.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Insight {
    pub key: String,
    pub beyond: Beyond,
    /// Its words. Blank until Casimir writes them.
    pub text: String,
    /// One of the story's own, which can raise a standing to Chosen.
    #[serde(default)]
    pub chosen: bool,
}

/// The whole of `data/beyonds.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct BeyondBook {
    pub beyonds: Vec<BeyondDef>,
    pub insights: Vec<Insight>,
}

impl BeyondBook {
    pub fn insight(&self, key: &str) -> Option<&Insight> {
        self.insights.iter().find(|insight| insight.key == key)
    }

    /// The grave act with this key, and whom it offends.
    pub fn grave_act(&self, key: &str) -> Option<(Beyond, &GraveAct)> {
        self.beyonds.iter().find_map(|def| {
            let act = def.graves.iter().find(|act| act.key == key)?;
            Some((def.beyond, act))
        })
    }
}

/// What the game knows of the Beyonds, built into the program.
pub fn beyond_book() -> &'static BeyondBook {
    static BOOK: OnceLock<BeyondBook> = OnceLock::new();
    BOOK.get_or_init(|| {
        ron::from_str(include_str!("../../../data/beyonds.ron"))
            .expect("data/beyonds.ron is checked by the tests")
    })
}

/// How the player stands with the Beyonds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favor {
    /// Only those that are not 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub standings: BTreeMap<Beyond, i32>,
    /// The grave acts still to be atoned for with each Beyond that has
    /// forsaken the player: the one that brought them to it, and any since.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub owed: BTreeMap<Beyond, u32>,
    /// The Insights understood, by key.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub insights: BTreeSet<String>,
    /// The Apokruphal teachings the player has found, and how far they have
    /// come by each.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub paths: BTreeMap<Beyond, Path>,
    /// Hundredths of a hundredth of a tongue that Khaska's gift has added
    /// to study and that have not yet made a whole one.
    #[serde(default)]
    pub study_carry: u32,
}

impl Favor {
    pub fn is_empty(&self) -> bool {
        *self == Favor::default()
    }

    /// Whether the player adheres to the Apokruphal teaching of `beyond`.
    pub fn adheres(&self, beyond: Beyond) -> bool {
        self.paths.get(&beyond).is_some_and(|path| path.adheres)
    }

    /// The standing with `beyond` that counts now, from [`FORSAKEN`] to
    /// [`CHOSEN`]: the ordinary one, or the one its Apokruphal teaching
    /// gives while the player adheres to that.
    pub fn standing(&self, beyond: Beyond) -> i32 {
        match self.paths.get(&beyond) {
            Some(path) if path.adheres => path.standing,
            _ => self.ordinary(beyond),
        }
    }

    /// The ordinary standing with `beyond`, by Insights and grave acts, even
    /// while it is set aside.
    pub fn ordinary(&self, beyond: Beyond) -> i32 {
        self.standings.get(&beyond).copied().unwrap_or(0)
    }

    /// What `beyond` gives the player now.
    pub fn gift(&self, beyond: Beyond) -> u32 {
        beyond.gift_at(self.standing(beyond))
    }

    fn set(&mut self, beyond: Beyond, standing: i32) {
        if standing == 0 {
            self.standings.remove(&beyond);
        } else {
            self.standings.insert(beyond, standing);
        }
    }

    /// DEBUG: puts the standing that counts with `beyond` at `standing`,
    /// held to its range, with one act owed when that is Forsaken. No
    /// teaching goes below 0.
    pub(crate) fn pin(&mut self, beyond: Beyond, standing: i32) {
        if let Some(path) = self.paths.get_mut(&beyond).filter(|path| path.adheres) {
            path.standing = standing.clamp(0, CHOSEN);
            return;
        }
        let standing = standing.clamp(FORSAKEN, CHOSEN);
        self.set(beyond, standing);
        if standing == FORSAKEN {
            self.owed.insert(beyond, 1);
        } else {
            self.owed.remove(&beyond);
        }
    }

    /// `taught` hundredths of a tongue with Khaska's gift on top. What does
    /// not make a whole hundredth is kept for the next lesson.
    fn studied(&mut self, taught: u32) -> u32 {
        let extra = self.study_carry + taught * self.gift(Beyond::Khaska);
        self.study_carry = extra % 100;
        taught + extra / 100
    }
}

/// A grave act the player is thinking about in a talk: the choice to go back
/// to, and the node it was on offer at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doubt {
    pub act: String,
    pub node: String,
    pub choice: Choice,
}

/// The grave act among `actions`, by key.
pub(crate) fn grave_act_in(actions: &[Action]) -> Option<&str> {
    actions.iter().find_map(|action| match action {
        Action::GraveAct(key) => Some(key.as_str()),
        _ => None,
    })
}

/// The node of a talk that waits on a grave act: do it, or not.
/// ASSUMPTION: the words are invented.
pub(crate) fn doubt_node() -> Node {
    let choice = |text: &str| Choice {
        text: text.to_string(),
        when: Condition::Always,
        actions: Vec::new(),
        next: None,
    };
    Node {
        key: DOUBT.to_string(),
        line: String::new(),
        sprite: None,
        choices: vec![choice("(Do it anyway.)"), choice("(Think better of it.)")],
        hub: false,
        by: None,
    }
}

impl World {
    /// A grave act is done: the Beyond it offends stands 1 lower with the
    /// player, or, when it has forsaken them already, is owed one penance
    /// more. An adherent of its Apokruphal teaching offends nothing.
    pub(crate) fn offend(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let (beyond, act) = beyond_book()
            .grave_act(key)
            .ok_or_else(|| CommandError::UnknownGraveAct(key.to_string()))?;
        let mut events = vec![Event::GraveActDone {
            act: act.key.clone(),
        }];
        if self.favor.adheres(beyond) {
            events.extend(self.embrace(beyond, key));
            return Ok(events);
        }
        let before = self.favor.ordinary(beyond);
        let standing = (before - 1).max(FORSAKEN);
        if standing == FORSAKEN {
            *self.favor.owed.entry(beyond).or_insert(0) += 1;
        }
        if standing != before {
            self.favor.set(beyond, standing);
            events.push(Event::FavorChanged { beyond, standing });
        }
        Ok(events)
    }

    /// The player understands a Divine Insight, which raises its Beyond's
    /// standing by 1, once. An ordinary one goes no higher than
    /// [`FAVOURED`]. While its Beyond has forsaken the player nothing comes
    /// of it, and it can still be understood after penance. While the player
    /// adheres to an Apokruphal teaching it counts toward the standing they
    /// set aside.
    pub(crate) fn understand(&mut self, key: &str) -> Result<Vec<Event>, CommandError> {
        let insight = beyond_book()
            .insight(key)
            .ok_or_else(|| CommandError::UnknownInsight(key.to_string()))?;
        let beyond = insight.beyond;
        let before = self.favor.ordinary(beyond);
        if before == FORSAKEN || !self.favor.insights.insert(key.to_string()) {
            return Ok(Vec::new());
        }
        let most = if insight.chosen { CHOSEN } else { FAVOURED };
        let mut events = vec![Event::InsightGained {
            insight: key.to_string(),
        }];
        if before < most {
            self.favor.set(beyond, before + 1);
            if !self.favor.adheres(beyond) {
                events.push(Event::FavorChanged {
                    beyond,
                    standing: before + 1,
                });
            }
        }
        Ok(events)
    }

    /// Whose krypt the party stands in. Krypts are known by their names:
    /// "Krypt of Drake".
    pub fn krypt_here(&self) -> Option<Beyond> {
        if self.journey.is_some() || self.off_road.is_some() || self.camped {
            return None;
        }
        let place = self.place(self.party_at)?;
        let site = place.site(self.party_site?)?;
        if site.kind != SiteKind::Temple {
            return None;
        }
        Beyond::ALL
            .into_iter()
            .find(|beyond| site.name.split_whitespace().any(|w| w == beyond.name()))
    }

    /// The Beyond the player can do penance to here: one that has forsaken
    /// them, at its own krypt.
    pub fn penance_here(&self) -> Option<Beyond> {
        self.krypt_here()
            .filter(|beyond| self.favor.standing(*beyond) == FORSAKEN)
    }

    /// See [`crate::Command::DoPenance`]. It clears one grave act. The
    /// standing goes back to 0 with the last of them.
    pub(crate) fn atone(&mut self) -> Result<Vec<Event>, CommandError> {
        let beyond = self.penance_here().ok_or(CommandError::NoPenanceHere)?;
        let owed = self.favor.owed.remove(&beyond).unwrap_or(1);
        let left = owed.saturating_sub(1);
        let mut events = vec![Event::PenanceDone { beyond, left }];
        if left > 0 {
            self.favor.owed.insert(beyond, left);
        } else {
            self.favor.set(beyond, 0);
            events.push(Event::FavorChanged {
                beyond,
                standing: 0,
            });
        }
        Ok(events)
    }

    /// The warning before a grave act: said by the first companion able to
    /// speak, or the player's own thought.
    pub fn conscience(&self, act: &str) -> Option<String> {
        let (_, act) = beyond_book().grave_act(act)?;
        let able = |id| {
            let person = self.person(id).filter(|p| !p.is_player() && !p.dead)?;
            let down = self.fight.as_ref().is_some_and(|active| {
                let fighters = active.fight.fighters.values();
                fighters
                    .filter(|f| active.person_of(f.key) == Some(id))
                    .any(|f| !f.is_up())
            });
            (!down).then_some(person)
        };
        let speaker = self.company_here().into_iter().find_map(able);
        Some(match speaker {
            Some(person) => format!("{}: \"{}\"", person.name, act.warning),
            None => format!("You think: \"{}\"", act.warning),
        })
    }

    /// The warning the talk waits on, while the player thinks about a grave
    /// act.
    pub fn talk_warning(&self) -> Option<String> {
        self.conversation?;
        if self.current_node_key() != DOUBT {
            return None;
        }
        self.conscience(&self.conversation_doubt.as_ref()?.act)
    }

    /// The warning the fallen foe's fate waits on, once the player has chosen
    /// to kill someone who yielded.
    pub fn fate_warning(&self) -> Option<String> {
        self.fight.as_ref()?.warned?;
        self.conscience(KILL_THE_YIELDED)
    }

    /// What study teaches the player in place of `taught`.
    pub(crate) fn study_teaches(&mut self, taught: u32) -> u32 {
        self.favor.studied(taught)
    }

    /// How the player feels `minutes` of `activity` begun at `from`: runs of
    /// minutes with the percent of the strain felt in each. `percent` is
    /// what the sheet makes of it ([`crate::Character::road_strain_percent`]),
    /// and the gifts of Drake, for rough ground, and Jhaspyr, for daylight,
    /// come off that.
    pub(crate) fn player_strain(
        &self,
        percent: u32,
        activity: Activity,
        from: WorldTime,
        minutes: u32,
    ) -> [(u32, u32); 2] {
        let Activity::Travel { terrain, .. } = activity else {
            return [(percent, minutes), (percent, 0)];
        };
        let rough = if terrain == Terrain::Rough {
            self.favor.gift(Beyond::Drake)
        } else {
            0
        };
        let percent = percent.saturating_sub(rough);
        let by_day = self.favor.gift(Beyond::Jhaspyr);
        let light = if by_day == 0 {
            0
        } else {
            self.light_minutes(from, minutes)
        };
        [
            (percent.saturating_sub(by_day), light),
            (percent, minutes - light),
        ]
    }

    /// How many of the `minutes` from `from` on are daylight where the party
    /// is.
    fn light_minutes(&self, from: WorldTime, minutes: u32) -> u32 {
        let latitude = self.party_latitude();
        let mut at = from;
        let mut light = 0;
        for _ in 0..minutes {
            light += u32::from(is_daylight(at, latitude));
            at.minute += 1;
            if at.minute == MINUTES_PER_DAY {
                at = WorldTime {
                    date: at.date.next_day(),
                    minute: 0,
                };
            }
        }
        light
    }
}
