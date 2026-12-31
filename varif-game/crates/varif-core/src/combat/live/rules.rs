//! The numbers of a real-time fight, from `data/combat.ron`.

use super::super::{Combatant, Contact, Weapon, WeaponClass};
use super::CELL;
use crate::rng::roll_range;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The file, in the data folder.
pub const COMBAT_FILE: &str = "combat.ron";

/// What comes of a blow that reaches someone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlowRules {
    /// A chance to hit from which a fighter never misses.
    pub never_miss_at: u32,
    /// Misses out of 100 of what a fighter is short of that.
    pub miss_share: u32,
    pub most_misses: u32,
    /// Out of 100, the damage of a glancing blow and of one a guard meets.
    pub glancing_share: u32,
    pub guarded_share: u32,
}

impl BlowRules {
    /// The chance out of 100 that a blow of someone whose chance to hit is
    /// `clean` misses. The rest, past `clean`, glances.
    pub fn misses(&self, clean: u32) -> u32 {
        let short = self.never_miss_at.saturating_sub(clean);
        (short * self.miss_share / 100)
            .min(self.most_misses)
            .min(100u32.saturating_sub(clean))
    }

    /// What `draw` makes of a blow with this chance to hit, at a target who
    /// has their guard up to it or not. `None` for a miss.
    pub fn contact(&self, draw: u64, clean: u32, guarded: bool) -> Option<Contact> {
        let roll = roll_range(draw, 0, 99);
        if roll >= 100 - self.misses(clean) {
            None
        } else if guarded {
            Some(Contact::Guarded)
        } else if roll < clean {
            Some(Contact::Clean)
        } else {
            Some(Contact::Glancing)
        }
    }
}

/// How far the player's people keep to what they are told ([`super::Style`]),
/// in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keeps {
    /// From the player, for one who stays close.
    pub close: u32,
    /// From their ground, for one who holds it.
    pub hold: u32,
    /// From the foes, for one who keeps back.
    pub back: u32,
}

/// Taking hold of someone ([`super::grapple`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grapples {
    /// Ticks from reaching out to closing the hand.
    pub wind: u32,
    /// Hundredths of a cell, from body to body, and degrees either side.
    pub reach: u32,
    pub arc: u32,
    /// The chance out of 100 to get the better of an equal, and what is added
    /// for each size, each hundred of vitality and each level more.
    pub even: u32,
    pub for_size: u32,
    pub for_vitality: u32,
    pub for_level: u32,
    /// The chance out of 100, each second, that whoever is held tries.
    pub struggles: u32,
    /// Ticks of holding that cost the holder a point of fatigue; what a try
    /// costs whoever is held, and being thrown.
    pub tires_every: u32,
    pub struggle_tires: u32,
    pub throw_tires: u32,
    /// Walking speed out of 100 with someone in hand.
    pub pace: u32,
    /// Ticks someone thrown lies there, and what is added to the chance of a
    /// clean blow at them, or at someone held.
    pub lies_for: u32,
    pub helpless: u32,
    /// The chance out of 100, each second, that someone told to give up does;
    /// what is added for all their health lost, and for having lost heart.
    pub gives_up: u32,
    pub gives_up_hurt: u32,
    pub gives_up_afraid: u32,
}

/// Walking speed out of 100 while doing each of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paces {
    pub running: u32,
    pub sprinting: u32,
    /// Sprinting with no fatigue left.
    pub spent: u32,
    pub winding: u32,
    pub guarding: u32,
    pub recovering: u32,
    pub speaking: u32,
}

/// How a weapon handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handling {
    /// Ticks from starting to the blow landing, or the shot.
    pub wind: u32,
    /// Ticks after it before anything else.
    pub recover: u32,
    /// Hundredths of a cell, from body to body.
    pub reach: u32,
    /// Degrees either side of straight ahead that it covers.
    pub arc: u32,
    /// The most it can strike at once.
    pub most: usize,
    /// Hundredths of a cell a shot flies in a tick, for a weapon that shoots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<u32>,
}

impl Handling {
    /// How far it reaches past the bodies, in 1024ths of a cell.
    pub fn reach(&self) -> i64 {
        i64::from(self.reach) * CELL / 100
    }
}

/// The whole of `data/combat.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatRules {
    pub blows: BlowRules,
    /// How long everyone but the player winds up, out of 100 of the weapon's
    /// own time.
    pub warning: u32,
    /// Ticks they wait between blows, least and most.
    pub rest: (u32, u32),
    /// The chance out of 100 that they guard against a blow they see coming.
    pub guards: u32,
    /// How many of a side press one target at once.
    pub press: usize,
    pub pace: Paces,
    pub keeps: Keeps,
    pub grapple: Grapples,
    /// How far off a friend hears their name called, in cells.
    pub name_carries: u32,
    /// Ticks it takes to get down from a horse.
    pub get_down: u32,
    /// Ticks it takes to change what is in the hands.
    pub change_weapon: u32,
    /// Ticks of sprinting that cost a point of fatigue.
    pub sprint_ticks: u32,
    /// Ticks of holding a bow drawn that cost a point of fatigue.
    pub hold_ticks: u32,
    /// In cells: how far those who run must be to be let go, how far those
    /// after the party must fall behind for it to be away, and how far those
    /// who run go.
    pub let_go_at: u32,
    pub lost_at: u32,
    pub run_for: u32,
    /// Cells at which an unaware animal notices the party, and the most
    /// seconds it stays unaware.
    pub noticed_at: u32,
    pub unaware_for: u32,
    pub fists: Handling,
    pub beast: Handling,
    /// Added to a beast's reach for each size over a person's.
    pub beast_reach: u32,
    /// By the kind of weapon ([`crate::trade::Good::arm`]).
    pub arms: BTreeMap<String, Handling>,
    /// For a weapon of none of those kinds, the kind it handles like.
    pub like: BTreeMap<WeaponClass, String>,
}

/// The game's own [`CombatRules`].
pub fn rules() -> &'static CombatRules {
    static RULES: OnceLock<CombatRules> = OnceLock::new();
    RULES.get_or_init(|| {
        CombatRules::parse(include_str!("../../../../../data/combat.ron"))
            .expect("data/combat.ron is checked by the tests")
    })
}

impl CombatRules {
    pub fn parse(text: &str) -> Result<CombatRules, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// What is wrong with the numbers, for `check-data`.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let named = self.arms.iter().map(|(kind, how)| (kind.as_str(), how));
        for (kind, how) in named.chain([("fists", &self.fists), ("beast", &self.beast)]) {
            if how.wind == 0 || how.reach == 0 || how.most == 0 || how.shot == Some(0) {
                problems.push(format!("\"{kind}\" can strike nobody"));
            }
            if how.arc > 90 {
                problems.push(format!("\"{kind}\" covers more than 90 degrees a side"));
            }
        }
        if self.grapple.wind == 0 || self.grapple.tires_every == 0 {
            problems.push("nobody can be taken hold of".into());
        }
        for class in WeaponClass::ALL {
            match self.like.get(&class) {
                Some(kind) if self.arms.contains_key(kind) => {}
                _ => problems.push(format!("a {class:?} weapon handles like nothing")),
            }
        }
        for good in &crate::trade::trade_book().goods {
            let weapon = good.item.weapon();
            let (Some(weapon), Some(kind)) = (weapon, &good.arm) else {
                continue;
            };
            match self.arms.get(kind) {
                None => problems.push(format!("there is no handling for \"{kind}\"")),
                Some(how) if how.shot.is_some() != weapon.is_ranged() => {
                    problems.push(format!("\"{kind}\" is shot in only one of the files"));
                }
                Some(_) => {}
            }
        }
        problems
    }

    /// How `fighter` strikes, with a weapon of this kind in hand if it is
    /// known.
    pub fn handling(&self, fighter: &Combatant, kind: Option<&str>) -> Handling {
        if fighter.mob.is_some() {
            let over = u32::from(fighter.size.saturating_sub(1));
            return Handling {
                reach: self.beast.reach + self.beast_reach * over,
                ..self.beast
            };
        }
        if fighter.weapon == Weapon::FISTS {
            return self.fists;
        }
        let like = || self.arms.get(self.like.get(&fighter.weapon.class)?);
        kind.and_then(|kind| self.arms.get(kind))
            .filter(|how| how.shot.is_some() == fighter.weapon.is_ranged())
            .or_else(like)
            .copied()
            .unwrap_or(self.fists)
    }
}
