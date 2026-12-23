//! What the winner of a fight does with the fallen (combat spec 7,
//! milestone C6; NPC Combat AI design 6.3 and 6.4).
//!
//! Decided (Casimir, 8 Dec 2026): at 0 health a fighter is Downed and the
//! winner decides what happens. There is an option for a lethal total
//! defeat, but the default is one of several non-lethal outcomes, and the
//! outcome set and the default are configurable per faction. So each
//! faction may carry a [`DefeatTable`] in `factions.ron`; a faction without
//! one goes by its parent's, and [`DefeatTable::default`] when none above
//! has one.
//!
//! When the party wins, the player chooses a [`Fate`] for each fallen foe
//! ([`crate::Command::ChooseFate`]). When another side wins, it draws one
//! from its table ([`pick_fate`]). The same table decides whether that side
//! takes a party member's yield ([`accepts_yield`]).
//!
//! [`Fate::Haunt`] is the wraiths' default for the player (combat spec 7
//! and 9.1, Decided 8 Dec 2026): it leaves the player alive and starts a
//! haunt ([`crate::combat::Haunt`], C8). Only a spirit's table may give it,
//! and only to the player.

use super::fighter::Side;
use super::key::ActorKey;
use super::{Fight, Purpose, OUTSIDE_SUB_STEPS};
use crate::captivity::CaptorKind;
use crate::rng::{roll_chance, roll_range};
use serde::{Deserialize, Serialize};

/// What happens to a fighter who was Downed or yielded, once the fight is
/// lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Fate {
    /// Killed where they lie.
    Kill,
    /// Their coins and trade goods are taken, and any horse beyond the one
    /// they ride. Never something with a part in a story, or what they wear.
    Rob,
    /// Taken captive. The player is held, with every companion who went
    /// down ([`crate::captivity`]). Someone the player takes walks bound with
    /// the party ([`crate::captives`]).
    Capture,
    /// Left where they lie, to get up when the winners have gone.
    Leave,
    /// Left alive, but the spirit that won follows the player: a haunt
    /// begins (combat spec 9.1, C8). Only a spirit gives it, and only to
    /// the player; the player never chooses it.
    Haunt,
}

impl Fate {
    pub const ALL: [Fate; 5] = [
        Fate::Kill,
        Fate::Rob,
        Fate::Capture,
        Fate::Leave,
        Fate::Haunt,
    ];

    /// The fates the player can choose for a fallen foe: all but
    /// [`Fate::Haunt`].
    pub const CHOOSABLE: [Fate; 4] = [Fate::Kill, Fate::Rob, Fate::Capture, Fate::Leave];

    pub fn name(self) -> &'static str {
        match self {
            Fate::Kill => "Kill",
            Fate::Rob => "Rob",
            Fate::Capture => "Capture",
            Fate::Leave => "Leave",
            Fate::Haunt => "Haunt",
        }
    }

    pub fn is_lethal(self) -> bool {
        self == Fate::Kill
    }
}

/// The fates a winner allows for one kind of loser, and the one it means.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FateRule {
    /// Never empty, and with no repeats.
    pub allowed: Vec<Fate>,
    /// One of `allowed`.
    pub default: Fate,
}

impl FateRule {
    /// What is wrong with the rule, if anything.
    pub fn problem(&self) -> Option<String> {
        if !self.allowed.contains(&self.default) {
            return Some(format!(
                "the default fate {} is not among the allowed",
                self.default.name()
            ));
        }
        for (i, fate) in self.allowed.iter().enumerate() {
            if self.allowed[..i].contains(fate) {
                return Some(format!("the fate {} is allowed twice", fate.name()));
            }
        }
        None
    }

    /// The same rule with `fate` ruled out, and Leave when nothing else is
    /// left or `fate` was the one meant.
    pub fn without(&self, fate: Fate) -> FateRule {
        let mut rule = self.clone();
        rule.allowed.retain(|allowed| *allowed != fate);
        if rule.default == fate {
            rule.default = Fate::Leave;
        }
        if !rule.allowed.contains(&rule.default) {
            rule.allowed.push(rule.default);
        }
        rule
    }

    /// The rule on perilous roads ([`crate::World::perilous_roads`]):
    /// robbers and the law may kill too. It is never what they mean to do.
    pub fn on_perilous_roads(&self, winner: CaptorKind) -> FateRule {
        let mut rule = self.clone();
        let kills = matches!(winner, CaptorKind::Robbers | CaptorKind::Law);
        if kills && !rule.allowed.contains(&Fate::Kill) {
            rule.allowed.push(Fate::Kill);
        }
        rule
    }

    /// What those whose kin or lord the player murdered do
    /// ([`crate::vengeance`]).
    fn vengeful() -> FateRule {
        FateRule {
            allowed: vec![Fate::Capture, Fate::Kill, Fate::Leave],
            default: Fate::Capture,
        }
    }

    fn non_lethal_default() -> FateRule {
        FateRule {
            allowed: vec![Fate::Rob, Fate::Capture, Fate::Leave],
            default: Fate::Leave,
        }
    }
}

/// A winner's fates for the player and for everyone else on the losing
/// side (combat spec 7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefeatTable {
    pub player: FateRule,
    pub followers: FateRule,
}

impl Default for DefeatTable {
    /// PLACEHOLDER: Rob, Capture or Leave, meaning Leave, for everyone.
    fn default() -> DefeatTable {
        DefeatTable {
            player: FateRule::non_lethal_default(),
            followers: FateRule::non_lethal_default(),
        }
    }
}

impl DefeatTable {
    /// Usually Capture, and sometimes Kill, for everyone: someone whose kin
    /// or lord the player murdered ([`crate::vengeance`]).
    pub fn vengeful() -> DefeatTable {
        DefeatTable {
            player: FateRule::vengeful(),
            followers: FateRule::vengeful(),
        }
    }

    /// Leave, and only Leave, for everyone: an animal that drives the party
    /// off (C5).
    pub fn leave_only() -> DefeatTable {
        let leave = FateRule {
            allowed: vec![Fate::Leave],
            default: Fate::Leave,
        };
        DefeatTable {
            player: leave.clone(),
            followers: leave,
        }
    }

    pub fn rule(&self, is_player: bool) -> &FateRule {
        if is_player {
            &self.player
        } else {
            &self.followers
        }
    }

    /// What is wrong with the table, if anything. A haunt follows the
    /// player alone (combat spec 9.1), so followers are never given
    /// [`Fate::Haunt`].
    pub fn problem(&self) -> Option<String> {
        self.player
            .problem()
            .map(|p| format!("for the player, {p}"))
            .or_else(|| {
                self.followers
                    .problem()
                    .map(|p| format!("for followers, {p}"))
            })
            .or_else(|| {
                self.followers.allowed.contains(&Fate::Haunt).then(|| {
                    "a haunt follows the player, so followers cannot be given Haunt".to_string()
                })
            })
    }

    /// True when the table can give [`Fate::Haunt`]: only a spirit's may.
    pub fn haunts(&self) -> bool {
        self.player.allowed.contains(&Fate::Haunt)
    }
}

/// Out of 100, the chance a winner that draws a fate keeps its default
/// (AI design 6.4). The other allowed fates share the rest evenly.
/// PLACEHOLDER: the design shares the rest by the archetype's weights,
/// which do not exist yet.
pub const DEFAULT_FATE_PCT: u32 = 70;

/// Draw index of the yield acceptance, on [`Purpose::Ai`] in the sub-step
/// the yield lands. The planner's own draws are all outside the sub-steps,
/// so they never share a key with it.
pub const D_ACCEPT: u64 = 4;

/// A side with lethal intent whose fighters' aggression weight is below
/// this takes a yield anyway (AI design 6.3). PLACEHOLDER.
pub const ACCEPT_BELOW_AGGRESSION: i64 = 50;

/// Out of 100, the chance a side with lethal intent that is neither losing
/// nor calm takes a yield. PLACEHOLDER.
pub const ACCEPT_LETHAL_PCT: u32 = 25;

/// The fate a winning side gives `loser`, by `rule` (AI design 6.4): the
/// default 70 times in 100, else one of the other allowed fates. The draw is
/// keyed by the loser, outside the sub-steps, on [`Purpose::Fate`], so the
/// same fight always gives the same fates.
pub fn pick_fate(fight: &Fight, loser: ActorKey, rule: &FateRule) -> Fate {
    let others: Vec<Fate> = rule
        .allowed
        .iter()
        .copied()
        .filter(|fate| *fate != rule.default)
        .collect();
    if others.is_empty() {
        return rule.default;
    }
    let roll = fight.draw(OUTSIDE_SUB_STEPS, loser, Purpose::Fate, 0);
    if roll_chance(roll, DEFAULT_FATE_PCT) {
        return rule.default;
    }
    let pick = roll_range(
        fight.draw(OUTSIDE_SUB_STEPS, loser, Purpose::Fate, 1),
        0,
        others.len() as u32 - 1,
    );
    others[pick as usize]
}

/// Whether `side` takes `yielder`'s yield in sub-step `sub_step` (AI design
/// 6.3). The party always does: the player chooses the fate after. Any
/// other side refuses if it hunts in a pack, and otherwise takes it when
/// the fate it means for the yielder is not lethal, when it is losing, when
/// its fighters are not aggressive, or on a draw.
///
/// The yielder counts as the player when it leads the party (the fight
/// gives the player that profile).
pub fn accepts_yield(fight: &Fight, side: Side, yielder: ActorKey, sub_step: u8) -> bool {
    if side == Side::PARTY {
        return true;
    }
    let deciders: Vec<_> = fight
        .fighters
        .values()
        .filter(|f| f.side == side && f.is_up())
        .collect();
    if deciders.is_empty() {
        return true;
    }
    let defs: Vec<_> = deciders
        .iter()
        .map(|f| fight.ai.def(fight.ai.profile(f).archetype))
        .collect();
    // A hunting animal never takes a yield (AI design 6.3).
    if defs.iter().any(|def| def.animal && def.pack) {
        return false;
    }
    let Some(loser) = fight.fighter(yielder) else {
        return true;
    };
    let is_player = loser.side == Side::PARTY && fight.ai.profile(loser).leader;
    if !fight
        .ai
        .defeat_table(side)
        .rule(is_player)
        .default
        .is_lethal()
    {
        return true;
    }
    let others = fight
        .fighters
        .values()
        .filter(|f| f.side != side && f.is_up() && f.key != yielder)
        .count();
    if deciders.len() < others {
        return true;
    }
    let aggression = defs
        .iter()
        .map(|def| def.weights.aggression)
        .max()
        .unwrap_or(0);
    if aggression < ACCEPT_BELOW_AGGRESSION {
        return true;
    }
    roll_chance(
        fight.draw(sub_step, yielder, Purpose::Ai, D_ACCEPT),
        ACCEPT_LETHAL_PCT,
    )
}
