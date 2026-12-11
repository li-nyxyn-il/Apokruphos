//! A fighter's numbers for the length of a fight.

use super::grid::{Cell, RangeBand};
use super::key::ActorKey;
use super::wound::Severity;
use crate::character::{Character, EffectKind, EffectPayload, EquipSlot};
use serde::{Deserialize, Serialize};

/// What a weapon does to flesh. Nothing reads it yet beyond the log;
/// wounds and armour types will.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DamageKind {
    Cut,
    Pierce,
    Blunt,
}

/// A weapon's numbers, as an item's [`EffectPayload::Weapon`] carries them.
///
/// A weapon whose reach is past [`RangeBand::Engaged`] is a ranged weapon:
/// its attack is a shot (combat spec 4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Weapon {
    pub min: u32,
    pub max: u32,
    pub reach: RangeBand,
    pub kind: DamageKind,
}

impl Weapon {
    /// Bare hands. PLACEHOLDER: 1 to 4 blunt, Engaged.
    pub const FISTS: Weapon = Weapon {
        min: 1,
        max: 4,
        reach: RangeBand::Engaged,
        kind: DamageKind::Blunt,
    };

    pub fn is_ranged(&self) -> bool {
        self.reach > RangeBand::Engaged
    }
}

/// Which side of a fight a fighter is on. Sides are numbers so that a
/// three-way fight needs nothing new.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Side(pub u8);

impl Side {
    /// The player's side, by convention.
    pub const PARTY: Side = Side(0);
}

/// Whether a fighter is still in the fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Standing {
    /// On their feet.
    Up,
    /// At 0 health. Their orders stop; the winner decides what happens
    /// (combat spec 7). The body keeps its cell.
    Downed,
    /// Left the fight through an exit cell. They no longer hold a cell.
    Fled,
    /// Gave up. Their orders stop and nobody strikes them; the body keeps
    /// its cell. The winner decides what happens (combat spec 7).
    Yielded,
}

/// Move speeds, in sixteenths of a cell per sub-step (combat spec 4.10).
pub const SPEED_SLOW: u32 = 12;
pub const SPEED_NORMAL: u32 = 16;
pub const SPEED_BRISK: u32 = 20;

/// Move speed from vitality: under 50 slow, 50 to 99 normal, 100 or more
/// brisk (combat spec 5).
pub fn speed_for_vitality(vitality: u32) -> u32 {
    match vitality {
        0..=49 => SPEED_SLOW,
        50..=99 => SPEED_NORMAL,
        _ => SPEED_BRISK,
    }
}

/// One fighter in a [`super::Fight`]: a copy of what the rules read, taken
/// when the fight opens. The fight changes this copy; writing health and
/// fatigue back to the sheet is the world's job when the fight ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Combatant {
    pub key: ActorKey,
    pub side: Side,
    pub cell: Cell,
    pub standing: Standing,
    pub health: u32,
    pub max_health: u32,
    pub fatigue: u32,
    pub resilience: u32,
    pub level: u32,
    /// Vitality added on top of `floor(sqrt(health * fatigue))` by effects.
    pub vitality_bonus: u32,
    pub weapon: Weapon,
    /// Flat damage taken off each hit, from worn armour.
    pub armour: u32,
    /// Size class, for who keeps a contested cell. 1 for a person. Larger
    /// footprints are not built yet.
    pub size: u8,
    /// Wounds taken in this fight, in order (C6). The world writes them to
    /// the sheet when the fight ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wounds: Vec<Severity>,
    /// A fixed move speed in sixteenths of a cell per sub-step, for a mob
    /// (C5: its definition's `combat_speed`). `None` reads vitality.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pace: Option<u32>,
}

impl Combatant {
    /// A plain fighter: full base stats, level 1, bare hands, no armour.
    /// Tests and placeholder mobs start from this.
    pub fn new(key: ActorKey, side: Side, cell: Cell) -> Combatant {
        Combatant {
            key,
            side,
            cell,
            standing: Standing::Up,
            health: crate::BASE_HEALTH,
            max_health: crate::BASE_HEALTH,
            fatigue: crate::BASE_FATIGUE,
            resilience: crate::BASE_RESILIENCE,
            level: crate::BASE_LEVEL,
            vitality_bonus: 0,
            weapon: Weapon::FISTS,
            armour: 0,
            size: 1,
            wounds: Vec::new(),
            pace: None,
        }
    }

    /// A fighter from a person's sheet. Health counts equipment health; the
    /// weapon is the first weapon effect on the main hand, then the off hand,
    /// else bare hands; armour adds every worn armour effect.
    pub fn from_sheet(key: ActorKey, side: Side, cell: Cell, sheet: &Character) -> Combatant {
        let health = sheet.effective_health();
        let weapon = [EquipSlot::MainHand, EquipSlot::OffHand]
            .into_iter()
            .filter_map(|slot| sheet.in_slot(slot))
            .flat_map(|item| item.effects.iter())
            .find_map(|effect| match (&effect.kind, &effect.payload) {
                (EffectKind::Equipment, EffectPayload::Weapon(weapon)) => Some(*weapon),
                _ => None,
            })
            .unwrap_or(Weapon::FISTS);
        let armour = sheet
            .equipped
            .iter()
            .flat_map(|worn| worn.item.effects.iter())
            .filter_map(|effect| match (&effect.kind, &effect.payload) {
                (EffectKind::Equipment, EffectPayload::Armour { reduce }) => Some(*reduce),
                _ => None,
            })
            .fold(0u32, u32::saturating_add);
        // Vitality from effects is whatever the sheet adds above the floor.
        let floor = (u64::from(sheet.health) * u64::from(sheet.fatigue)).isqrt() as u32;
        Combatant {
            key,
            side,
            cell,
            standing: Standing::Up,
            health,
            max_health: health.max(crate::BASE_HEALTH),
            fatigue: sheet.fatigue,
            resilience: sheet.resilience,
            level: sheet.level,
            vitality_bonus: sheet.vitality().saturating_sub(floor),
            weapon,
            armour,
            size: 1,
            wounds: Vec::new(),
            pace: None,
        }
    }

    pub fn is_up(&self) -> bool {
        self.standing == Standing::Up
    }

    /// `floor(sqrt(health * fatigue))` plus effects, from the fight's own
    /// numbers.
    pub fn vitality(&self) -> u32 {
        ((u64::from(self.health) * u64::from(self.fatigue)).isqrt() as u32)
            .saturating_add(self.vitality_bonus)
    }

    /// `floor(sqrt(resilience * health))`.
    pub fn fortitude(&self) -> u32 {
        (u64::from(self.resilience) * u64::from(self.health)).isqrt() as u32
    }

    /// Sixteenths of a cell per sub-step. Read at the start of each round,
    /// so a wounded fighter slows from the next round on.
    pub fn speed(&self) -> u32 {
        self.pace
            .unwrap_or_else(|| speed_for_vitality(self.vitality()))
    }

    /// A fighter from a species' definition (C5): its health, its bite or
    /// claw as an Engaged weapon, its hide as armour, its fixed pace and
    /// size. Its level is its threat, at least 1. PLACEHOLDER: fatigue and
    /// resilience at the base a person starts with.
    pub fn from_mob(key: ActorKey, side: Side, cell: Cell, def: &crate::mob::MobDef) -> Combatant {
        let mut fighter = Combatant::new(key, side, cell);
        fighter.health = def.health;
        fighter.max_health = def.health;
        fighter.level = u32::from(def.threat).max(1);
        fighter.weapon = Weapon {
            min: def.damage.0,
            max: def.damage.1,
            reach: RangeBand::Engaged,
            kind: def.damage_kind,
        };
        fighter.armour = def.armour;
        fighter.size = def.size;
        fighter.pace = Some(def.combat_speed);
        fighter
    }
}
