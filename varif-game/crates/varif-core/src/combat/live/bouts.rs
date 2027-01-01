//! Fights in real time that play themselves, nobody at the keyboard, to weigh
//! the weapons and the ways of fighting against each other: `sim-arms`.

use super::*;
use crate::combat::{AiProfile, Archetype, FightGrid, Outcome, FOES};
use crate::mob::{mob, MobId};
use crate::space::WorldCell;
use crate::trade::trade_book;

/// The kinds of weapon weighed, by the key of the common one of each kind in
/// `data/trade.ron`, dearest first.
pub const ARMS: [&str; 10] = [
    "saber",
    "sword",
    "long-bow",
    "pike",
    "spear",
    "axe",
    "short-bow",
    "dagger",
    "staff",
    "club",
];

/// How far apart the sides start and how far apart a side stands, in cells.
const APART: i32 = 9;
const ABREAST: i32 = 2;
/// Morale that nothing breaks.
const STAUNCH: i32 = 100_000;
/// Seconds after which nobody has won.
const LONGEST: u32 = 180;

/// Flat, open ground without end.
struct Open;

impl Footing for Open {
    fn at(&self, _: WorldCell) -> Option<(i16, u8)> {
        Some((0, 0))
    }
}

/// One side of a bout: how many, with which of [`ARMS`], and how they fight.
/// Or a group of the species `arm` names, with its own teeth, that the first
/// of them leads.
/// The party's own people never lose heart.
#[derive(Clone, Copy, Debug)]
pub struct Band {
    pub many: u32,
    pub arm: &'static str,
    pub archetype: Archetype,
    pub morale: i32,
}

impl Band {
    /// So many brawlers who stand to the end.
    pub fn of(many: u32, arm: &'static str) -> Band {
        Band {
            many,
            arm,
            archetype: Archetype::Brawler,
            morale: STAUNCH,
        }
    }
}

/// Plays `party` against `foes` on open ground until one side is down or
/// runs, and says which side stood. `None` when neither did, or both.
pub fn bout(party: Band, foes: Band, seed: u64) -> Option<Side> {
    let mut fighters = Vec::new();
    let mut at = BTreeMap::new();
    let mut kinds = BTreeMap::new();
    let mut profiles = BTreeMap::new();
    let ends = [(Side::PARTY, party, 0, 0), (FOES, foes, APART, 100)];
    for (side, band, x, first) in ends {
        let good = trade_book().good(band.arm);
        let weapon = good.and_then(|good| good.item.weapon());
        let beast = mob(&MobId::new(band.arm));
        for n in 0..band.many {
            let key = ActorKey(first + 1 + u64::from(n));
            let here = Cell::new(0, 0);
            let mut fighter = match beast {
                Some(def) => Combatant::from_mob(key, side, here, def),
                None => Combatant::new(key, side, here),
            };
            if let Some(weapon) = weapon {
                fighter.weapon = weapon;
                kinds.insert(key, band.arm.to_string());
            }
            let faces = Way::EAST.turned(if side == Side::PARTY { 0 } else { 4 });
            let spot = Spot::middle(WorldCell::new(x, ABREAST * n as i32));
            at.insert(key, (spot, faces));
            let mut profile = AiProfile::new(band.archetype, band.morale, fighter.cell);
            profile.leader = beast.is_some() && n == 0;
            profiles.insert(key, profile);
            fighters.push(fighter);
        }
    }
    let grid = FightGrid {
        origin: Some(WorldCell::new(0, 0)),
        ..FightGrid::open(1, 1)
    };
    let mut fight = Fight::new(0, seed, grid, fighters);
    fight.ai.profiles = profiles;
    let mut live = Live::new(&fight, None, &at, &kinds);
    let stands = |fight: &Fight, side| {
        let mut all = fight.fighters.values();
        all.any(|f| f.side == side && f.is_up() && !fight.ai.broken.contains(&f.key))
    };
    for _ in 0..LONGEST * TICKS_PER_SECOND {
        live.tick(&mut fight, &Open, None);
        match (stands(&fight, Side::PARTY), stands(&fight, FOES)) {
            (true, true) if fight.outcome.is_none() => {}
            (true, false) => return Some(Side::PARTY),
            (false, true) => return Some(FOES),
            _ => break,
        }
    }
    match fight.outcome {
        Some(Outcome::Won(side)) => Some(side),
        _ => None,
    }
}

/// Out of 100, how often `many` with the weapon `a` beat as many with `b`,
/// in `fights` from each end of the ground: the party's people and their foes
/// do not fight quite alike.
pub fn weigh(a: &'static str, b: &'static str, many: u32, fights: u32) -> u32 {
    let mut half_wins = 0;
    for seed in 0..u64::from(fights) {
        for (ours, theirs, us) in [(a, b, Side::PARTY), (b, a, FOES)] {
            half_wins += match bout(Band::of(many, ours), Band::of(many, theirs), seed) {
                Some(side) if side == us => 2,
                Some(_) => 0,
                None => 1,
            };
        }
    }
    half_wins * 100 / (4 * fights).max(1)
}
