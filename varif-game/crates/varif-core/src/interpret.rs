//! Who can talk to whom (levelling, step R3). A talk needs a tongue both
//! sides hold at [`TALK_LEVEL`], or someone in the party who shares one with
//! each of them.
//!
//! Without either, a conversation opens at [`POINTING`]: the player can greet
//! the other and trade by pointing, and nothing the person or a quest has to
//! say is on offer. Nothing a quest asks for can be lost this way. The first
//! talk of each day teaches a little of the tongue whether or not it was
//! understood ([`World::hear_tongue`]), so there is always a way back in.

use crate::character::{Character, Tongue};
use crate::dialogue::{Choice, Condition, Node};
use crate::ids::PersonId;
use crate::tongues::FLUENT;
use crate::world::World;

/// The level of a tongue both sides need to hold a conversation in it
/// (Casimir, 22 Dec 2026).
pub const TALK_LEVEL: u32 = 3;

/// The key of the node a conversation without a shared tongue is held at.
/// No tree has it: it is made on the spot.
pub const POINTING: &str = "<pointing>";

/// How the player and someone else understand each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Understanding {
    /// The person's sheet lists no tongue, so nothing is asked of the player.
    Unwritten,
    /// They talk in `tongue`, which both hold at `level` or better.
    Direct { tongue: Tongue, level: u32 },
    /// `interpreter`, of the party, carries the talk between them, and hears
    /// all of it. `level` is the lowest any of the three brings to it.
    Through { interpreter: PersonId, level: u32 },
    /// Neither. `level` is what their best shared tongue comes to.
    Pointing { level: u32 },
}

impl Understanding {
    /// True when a conversation can be held.
    pub fn can_talk(self) -> bool {
        !matches!(self, Understanding::Pointing { .. })
    }

    /// The level the talk is held at, from 0 to 7. Lines written for the
    /// learned ask for 5 ([`Condition::Tongue`]).
    pub fn level(self) -> u32 {
        match self {
            Understanding::Unwritten => FLUENT,
            Understanding::Direct { level, .. }
            | Understanding::Through { level, .. }
            | Understanding::Pointing { level } => level,
        }
    }
}

/// The tongue two people share best, and the level the weaker of them holds
/// it at. The first of [`Tongue::ALL`] wins a tie.
fn best_shared(one: &Character, other: &Character) -> (Tongue, u32) {
    let mut best = (Tongue::ALL[0], 0);
    for tongue in Tongue::ALL {
        let level = one.tongue_level(tongue).min(other.tongue_level(tongue));
        if level > best.1 {
            best = (tongue, level);
        }
    }
    best
}

impl World {
    /// How the player and the person understand each other now. A tongue of
    /// their own comes before an interpreter. Among interpreters the best
    /// serves, and of equals the first in the party.
    pub fn understanding(&self, id: PersonId) -> Understanding {
        let sheet_of = |id| self.person(id).and_then(|person| person.sheet.as_ref());
        let player = self.player_id();
        let (Some(me), Some(them)) = (player.and_then(sheet_of), sheet_of(id)) else {
            return Understanding::Unwritten;
        };
        if them.tongues.is_empty() && them.learning.is_empty() {
            return Understanding::Unwritten;
        }
        let (tongue, shared) = best_shared(me, them);
        if shared >= TALK_LEVEL {
            return Understanding::Direct {
                tongue,
                level: shared,
            };
        }
        let mut best: Option<(PersonId, u32)> = None;
        for helper in self.company_here() {
            if Some(helper) == player || helper == id {
                continue;
            }
            let alive = self.person(helper).filter(|person| !person.dead);
            let Some(sheet) = alive.and_then(|person| person.sheet.as_ref()) else {
                continue;
            };
            let level = best_shared(me, sheet).1.min(best_shared(sheet, them).1);
            if level >= TALK_LEVEL && best.is_none_or(|(_, most)| level > most) {
                best = Some((helper, level));
            }
        }
        match best {
            Some((interpreter, level)) => Understanding::Through { interpreter, level },
            None => Understanding::Pointing { level: shared },
        }
    }
}

/// The node of a talk without a shared tongue. ASSUMPTION: the player's words
/// are invented.
pub(crate) fn pointing_node() -> Node {
    Node {
        key: POINTING.to_string(),
        line: String::new(),
        sprite: None,
        choices: vec![Choice {
            text: "(Greet them.)".to_string(),
            when: Condition::Always,
            actions: Vec::new(),
            next: Some(crate::quest::BACK.to_string()),
        }],
        hub: true,
        by: None,
    }
}
