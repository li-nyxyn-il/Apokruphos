//! A fighter's numbers for the length of a fight.

use super::grid::{Cell, RangeBand};
use super::key::ActorKey;
use super::wound::Severity;
use crate::character::{Character, EffectKind, EffectPayload, Item};
use crate::mob::{MobId, Spirit};
use crate::rites::{RiteLore, RiteOdds};
use crate::skills::Skill;
use serde::{Deserialize, Serialize};

/// What a weapon does to flesh. Nothing reads it yet beyond the log;
/// wounds and armour types will.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DamageKind {
    Cut,
    Pierce,
    Blunt,
}

/// Which skill a weapon is wielded with ([`crate::skills`]). A weapon that
/// does not say is swung like a club.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum WeaponClass {
    Blade,
    Spear,
    Bow,
    #[default]
    Brawl,
}

impl WeaponClass {
    pub const ALL: [WeaponClass; 4] = [
        WeaponClass::Blade,
        WeaponClass::Spear,
        WeaponClass::Bow,
        WeaponClass::Brawl,
    ];

    pub fn skill(self) -> Skill {
        match self {
            WeaponClass::Blade => Skill::Blade,
            WeaponClass::Spear => Skill::Spear,
            WeaponClass::Bow => Skill::Bow,
            WeaponClass::Brawl => Skill::Brawl,
        }
    }

    fn is_brawl(&self) -> bool {
        *self == WeaponClass::Brawl
    }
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
    #[serde(default, skip_serializing_if = "WeaponClass::is_brawl")]
    pub class: WeaponClass,
    /// Added to the wielder's chance to hit, out of 100 (combat spec 4.10,
    /// `weapon_accuracy`).
    #[serde(default, skip_serializing_if = "no_rank")]
    pub hit: u32,
}

impl Weapon {
    /// Bare hands. PLACEHOLDER: 1 to 4 blunt, Engaged.
    pub const FISTS: Weapon = Weapon {
        min: 1,
        max: 4,
        reach: RangeBand::Engaged,
        kind: DamageKind::Blunt,
        class: WeaponClass::Brawl,
        hit: 0,
    };

    /// What a screen says of it: "Blade, 10 to 20 damage, +10 to hit".
    pub fn words(&self) -> String {
        let hit = match self.hit {
            0 => String::new(),
            hit => format!(", +{hit} to hit"),
        };
        let far = if self.is_ranged() { ", from afar" } else { "" };
        let skill = self.class.skill().name();
        format!("{skill}, {} to {} damage{hit}{far}", self.min, self.max)
    }

    /// The same weapon worn out: half the damage and no surer than bare
    /// hands. PLACEHOLDER.
    pub fn worn_out(self) -> Weapon {
        Weapon {
            min: (self.min / 2).max(1),
            max: (self.max / 2).max(1),
            hit: 0,
            ..self
        }
    }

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

/// Where a fighter's horse is (C7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MountState {
    /// Under its rider: the two are one unit.
    Ridden,
    /// The rider got down and the horse was led out of the fight.
    Dismounted,
    /// Killed under its rider, who was thrown (Decided, 8 Dec 2026: horses
    /// can be killed in fights).
    Killed,
    /// Bolted: its rider went down, or a wraith drained it to nothing. It
    /// leaves the fight and comes back after.
    Bolted,
}

/// A fighter's horse (combat spec 9, C7). A mounted rider and horse are one
/// planned unit on the rider's key, on one cell: the unit moves at the
/// horse's pace and holds its cell as the larger of the two, and a strike
/// on it lands on the rider or the horse by a draw.
///
/// ASSUMPTION: the unit is one fighter with the horse riding along, rather
/// than two fighters, because footprints larger than a cell are not built.
/// Whatever happens to the horse, it never has a cell of its own: a horse
/// that is killed, bolts or is led off leaves the field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mount {
    pub health: u32,
    pub max_health: u32,
    pub fatigue: u32,
    pub resilience: u32,
    pub armour: u32,
    /// Sixteenths of a cell per sub-step while ridden.
    pub pace: u32,
    pub size: u8,
    /// Wounds taken in this fight, in order. The world writes them to the
    /// horse when the fight ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wounds: Vec<Severity>,
    pub state: MountState,
}

/// What being mounted adds to the horse's own pace: the mounted bonus to
/// Move and Flee (combat spec 9). PLACEHOLDER. Rough ground would take it
/// away, but the scene has no ground kinds yet.
pub const MOUNTED_PACE_BONUS: u32 = 4;

impl Mount {
    /// A ridden horse from its species and what the horse has left.
    pub fn new(def: &crate::mob::MobDef, horse: &crate::mob::Condition) -> Mount {
        Mount {
            health: horse.health,
            max_health: horse.max_health(def),
            fatigue: horse.fatigue,
            resilience: horse.resilience,
            armour: def.armour,
            pace: def.combat_speed + MOUNTED_PACE_BONUS,
            size: def.size,
            wounds: Vec::new(),
            state: MountState::Ridden,
        }
    }

    pub fn is_ridden(&self) -> bool {
        self.state == MountState::Ridden
    }

    /// `floor(sqrt(resilience * health))`, as for a person.
    pub fn fortitude(&self) -> u32 {
        (u64::from(self.resilience) * u64::from(self.health)).isqrt() as u32
    }

    /// `floor(sqrt(fatigue * resilience))`, as for a person.
    pub fn willpower(&self) -> u32 {
        (u64::from(self.fatigue) * u64::from(self.resilience)).isqrt() as u32
    }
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

/// A spirit held by the first half of a rite, the naming (Rites and Wards
/// design). It ends when the rounds run out or the speaker is no longer on
/// their feet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    /// Who named it. Only they can speak the reversal, and only they can be
    /// struck by it.
    pub by: ActorKey,
    /// Rounds it still holds, this one included.
    pub rounds: u8,
}

/// Why a rite spoken correctly did nothing to a spirit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RiteUnmoved {
    /// A daemon answers only to someone who holds the office of Kraiark.
    NeedsKraiark,
    /// A daemon's body must be under a quarter of its health first.
    BodyTooStrong,
    /// Another speaker named it, and holds it.
    HeldByAnother,
    /// It was too far off to hear it.
    OutOfHearing,
}

impl RiteUnmoved {
    /// What a screen says of it.
    pub fn line(self) -> &'static str {
        match self {
            RiteUnmoved::NeedsKraiark => "A daemon answers only to a Kraiark.",
            RiteUnmoved::BodyTooStrong => {
                "A daemon answers only once its body is under a quarter of its health."
            }
            RiteUnmoved::HeldByAnother => "Another speaker holds it, and only they can finish.",
            RiteUnmoved::OutOfHearing => "It is too far off to hear.",
        }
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
    /// Hits the weapon still has in it before it is worn out
    /// ([`Item::condition`]). `None` for one that never wears: bare hands,
    /// claws, and whatever is no good in `data/trade.ron`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_left: Option<u32>,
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
    /// Set for a wraith or a kryptid (C7): its strikes drain resilience,
    /// and a plain wraith takes no harm from ordinary weapons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spirit: Option<Spirit>,
    /// Wears a special item against spirits ([`EffectPayload::SpiritBane`]):
    /// its weapon strikes harm a wraith and banish a spirit they bring down.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spirit_bane: bool,
    /// Rounds a ward still holds, this one included (C7). While it holds,
    /// spirits strike this fighter less often.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ward: u8,
    /// A spirit ended by a rite or brought down by a spirit-bane blow: it is
    /// banished, not just beaten (C7).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub banished: bool,
    /// Set while the naming holds this spirit: it cannot leave, and it
    /// strikes only the one who named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound: Option<Binding>,
    /// The horse under this fighter, and what became of it (C7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<Mount>,
    /// The species, for a mob: a rite is surer for one who knows its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mob: Option<MobId>,
    /// What the fighter brings to a rite.
    #[serde(default, skip_serializing_if = "RiteLore::is_empty")]
    pub rites: RiteLore,
    /// Ranks in the skill of the weapon in hand ([`crate::skills`]).
    #[serde(default, skip_serializing_if = "no_rank")]
    pub weapon_rank: u32,
    /// Ranks in Riding, which spare the horse.
    #[serde(default, skip_serializing_if = "no_rank")]
    pub riding: u32,
    /// Added to this fighter's chance to hit in the first round of the fight,
    /// after which it is 0 (Khodos's gift, [`crate::favor`]).
    #[serde(default, skip_serializing_if = "no_rank")]
    pub first_round_hit: u32,
    /// How many percent less a spirit drains from this fighter (Ilys's gift).
    #[serde(default, skip_serializing_if = "no_rank")]
    pub drain_spared: u32,
    /// Hundredths of a point spared that do not make a whole one yet.
    #[serde(default, skip_serializing_if = "no_rank")]
    pub spared_carry: u32,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

fn no_rank(rank: &u32) -> bool {
    *rank == 0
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
            weapon_left: None,
            armour: 0,
            size: 1,
            wounds: Vec::new(),
            pace: None,
            spirit: None,
            spirit_bane: false,
            ward: 0,
            banished: false,
            bound: None,
            mount: None,
            mob: None,
            rites: RiteLore::default(),
            weapon_rank: 0,
            riding: 0,
            first_round_hit: 0,
            drain_spared: 0,
            spared_carry: 0,
        }
    }

    /// A fighter from a person's sheet. Health counts equipment health; the
    /// weapon is the first weapon effect on the main hand, then the off hand,
    /// else bare hands; armour adds every worn armour effect.
    pub fn from_sheet(key: ActorKey, side: Side, cell: Cell, sheet: &Character) -> Combatant {
        let health = sheet.effective_health();
        let held = sheet.held_weapon();
        let weapon = held.and_then(Item::weapon).unwrap_or(Weapon::FISTS);
        let armour = sheet
            .equipped
            .iter()
            .flat_map(|worn| worn.item.effects.iter())
            .filter_map(|effect| match (&effect.kind, &effect.payload) {
                (EffectKind::Equipment, EffectPayload::Armour { reduce }) => Some(*reduce),
                _ => None,
            })
            .fold(0u32, u32::saturating_add);
        let spirit_bane = sheet
            .equipped
            .iter()
            .flat_map(|worn| worn.item.effects.iter())
            .any(|effect| {
                effect.kind == EffectKind::Equipment && effect.payload == EffectPayload::SpiritBane
            });
        // Vitality from effects is whatever the sheet adds above the floor.
        let floor = (u64::from(sheet.health) * u64::from(sheet.fatigue)).isqrt() as u32;
        Combatant {
            key,
            side,
            cell,
            standing: Standing::Up,
            health,
            // The wounded cap (combat spec 7) plus whatever equipment adds,
            // never below what the fighter has now.
            max_health: sheet
                .max_health()
                .saturating_add(health.saturating_sub(sheet.health))
                .max(health),
            fatigue: sheet.fatigue,
            resilience: sheet.resilience,
            level: sheet.level,
            vitality_bonus: sheet.vitality().saturating_sub(floor),
            weapon,
            weapon_left: held.and_then(Item::condition).map(|(left, _)| left),
            armour,
            size: 1,
            wounds: Vec::new(),
            pace: None,
            spirit: None,
            spirit_bane,
            ward: 0,
            banished: false,
            bound: None,
            mount: None,
            mob: None,
            rites: RiteLore::from_sheet(sheet),
            weapon_rank: sheet.skill(weapon.class.skill()),
            riding: sheet.skill(Skill::Riding),
            first_round_hit: 0,
            drain_spared: 0,
            spared_carry: 0,
        }
    }

    /// They hold something else in the middle of the fight: `before` is the
    /// fighter their sheet made with what they held, and `now` with what they
    /// hold. What the fight has done to them stays.
    pub(crate) fn change_hands(&mut self, before: &Combatant, now: &Combatant) {
        self.weapon = now.weapon;
        self.weapon_left = now.weapon_left;
        self.weapon_rank = now.weapon_rank;
        self.armour = now.armour;
        self.spirit_bane = now.spirit_bane;
        self.vitality_bonus = now.vitality_bonus;
        let moved = |of: u32| {
            of.saturating_add(now.max_health)
                .saturating_sub(before.max_health)
        };
        self.max_health = moved(self.max_health).max(1);
        // Nobody falls for putting something down.
        self.health = match self.health {
            0 => 0,
            health => moved(health).clamp(1, self.max_health),
        };
    }

    /// Takes one hit off what the weapon in hand has left. True when that
    /// was the last of it, and from then on it strikes worn out.
    pub(crate) fn wear_weapon(&mut self) -> bool {
        let Some(left) = self.weapon_left.filter(|left| *left > 0) else {
            return false;
        };
        self.weapon_left = Some(left - 1);
        if left > 1 {
            return false;
        }
        self.weapon = self.weapon.worn_out();
        true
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

    /// `floor(sqrt(fatigue * resilience))`: resistance to fear and spirit
    /// effects (combat spec 5).
    pub fn willpower(&self) -> u32 {
        (u64::from(self.fatigue) * u64::from(self.resilience)).isqrt() as u32
    }

    /// Sixteenths of a cell per sub-step. Read at the start of each round,
    /// so a wounded fighter slows from the next round on. A rider moves at
    /// the horse's pace.
    pub fn speed(&self) -> u32 {
        if let Some(mount) = self.mount.as_ref().filter(|m| m.is_ridden()) {
            return mount.pace;
        }
        self.pace
            .unwrap_or_else(|| speed_for_vitality(self.vitality()))
    }

    /// Size class for who keeps a contested cell: a mounted unit holds it
    /// as the larger of rider and horse.
    pub fn bulk(&self) -> u8 {
        match self.mount.as_ref().filter(|m| m.is_ridden()) {
            Some(mount) => self.size.max(mount.size),
            None => self.size,
        }
    }

    /// The horse under this fighter, if it is still ridden.
    pub fn ridden(&self) -> Option<&Mount> {
        self.mount.as_ref().filter(|m| m.is_ridden())
    }

    /// A plain wraith: ordinary weapons pass through it.
    pub fn is_immaterial(&self) -> bool {
        self.spirit.is_some_and(Spirit::is_immaterial)
    }

    /// Its strikes drain resilience instead of health (Decided, 8 Dec
    /// 2026). A kryptid's body drains too, as a wraith (combat spec 6,
    /// Proposed).
    pub fn drains(&self) -> bool {
        self.spirit.is_some()
    }

    /// The odds of this fighter speaking a rite correctly over `spirit`.
    /// `None` for one who does not know the litany.
    pub fn rite_odds(&self, spirit: &Combatant) -> Option<RiteOdds> {
        self.rites.odds(self.willpower(), spirit.mob.as_ref())
    }

    /// Why a rite this fighter speaks correctly over `spirit` would do
    /// nothing as things stand. `None` when it would take.
    pub fn rite_unmoved(&self, spirit: &Combatant) -> Option<RiteUnmoved> {
        if spirit.bound.is_some_and(|b| b.by != self.key) {
            return Some(RiteUnmoved::HeldByAnother);
        }
        if spirit.spirit != Some(Spirit::Daemon) {
            return None;
        }
        if !self.rites.kraiark {
            return Some(RiteUnmoved::NeedsKraiark);
        }
        let quarter = u64::from(spirit.health) * 4 < u64::from(spirit.max_health);
        (!quarter).then_some(RiteUnmoved::BodyTooStrong)
    }

    /// Whether this fighter may strike at `target`: a bound spirit strikes
    /// only the one who named it.
    pub fn may_strike(&self, target: ActorKey) -> bool {
        self.bound.is_none_or(|b| b.by == target)
    }

    /// Whether this fighter's strikes can do `target` any harm: a weapon
    /// passes through a wraith unless it is spirit-bane or the striker is
    /// a spirit itself.
    pub fn can_harm(&self, target: &Combatant) -> bool {
        !target.is_immaterial() || self.spirit_bane || self.drains()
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
            class: WeaponClass::Brawl,
            hit: 0,
        };
        fighter.armour = def.armour;
        fighter.size = def.size;
        fighter.pace = Some(def.combat_speed);
        fighter.spirit = def.spirit;
        fighter.mob = Some(def.id.clone());
        fighter
    }
}
