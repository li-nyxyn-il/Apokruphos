//! A character: who they are, what they can endure, and what they carry.
//!
//! The same sheet is used for the player, for NPCs and for followers. [`Role`]
//! says which. A follower is an NPC with that status set. A character's name
//! is the [`crate::Person`] they belong to. A person named only as cast can
//! still leave the sheet empty.

use crate::calendar::Date;
use crate::combat::{Weapon, Wound};
use crate::deeds::DeedDone;
use crate::faction::FactionId;
use crate::knowledge::Knowledge;
use crate::mob::{is_spirit, MobId};
use crate::rites::litany;
use crate::skills::{Skill, MAX_RANK};
use crate::tongues::{level_name, Learning};
use crate::world::World;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

mod items;
pub use items::*;

/// Youngest age the player can be. An NPC may be younger.
pub const MIN_AGE: u32 = 16;
/// Oldest age the player can be. An NPC may be older.
pub const MAX_AGE: u32 = 40;

/// Health a new character starts with.
pub const BASE_HEALTH: u32 = 100;
/// Fatigue a new character starts with.
pub const BASE_FATIGUE: u32 = 100;
/// Resilience a new character starts with.
pub const BASE_RESILIENCE: u32 = 100;
/// Level a new character starts at.
pub const BASE_LEVEL: u32 = 1;

/// Lowest attitude an NPC can hold toward the player. 0 is set against them.
pub const MIN_ATTITUDE: u32 = 0;
/// Highest attitude. 100 is devoted to the player.
pub const MAX_ATTITUDE: u32 = 100;
/// Attitude a new NPC starts at: neither set against the player nor devoted.
pub const BASE_ATTITUDE: u32 = 50;

/// A person's sex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Sex {
    Female,
    Male,
}

impl Sex {
    pub const ALL: [Sex; 2] = [Sex::Female, Sex::Male];

    pub fn name(self) -> &'static str {
        match self {
            Sex::Female => "female",
            Sex::Male => "male",
        }
    }
}

/// The colour of a person's blood. The Neck sorts people by it, and it is
/// the world's notion of race.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blood {
    /// The human baseline of the Neck.
    Red,
    /// Sky-coloured skin and inverted eyes. The aristocratic "blue blood"
    /// is the metaphor; this is the fact.
    Blue,
    /// The people of Kamlor and the far west.
    Black,
}

impl Blood {
    pub const ALL: [Blood; 3] = [Blood::Red, Blood::Blue, Blood::Black];

    pub fn name(self) -> &'static str {
        match self {
            Blood::Red => "red",
            Blood::Blue => "blue",
            Blood::Black => "black",
        }
    }
}

/// The people a character comes from.
///
/// These are the nine peoples in the ethnicity notes. Aphlian and Maphlian
/// are spelled as the bible and the dictionary spell them; those two notes
/// shorten the names to Aphian and Maphian, and the Yhlmahni note to Ylhmahi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Heritage {
    Aphlian,
    Maphlian,
    Shentzi,
    Ptormic,
    Vhinhili,
    Yhlgori,
    Yhlmahni,
    Theylix,
    Zechi,
}

impl Heritage {
    pub const ALL: [Heritage; 9] = [
        Heritage::Aphlian,
        Heritage::Maphlian,
        Heritage::Shentzi,
        Heritage::Ptormic,
        Heritage::Vhinhili,
        Heritage::Yhlgori,
        Heritage::Yhlmahni,
        Heritage::Theylix,
        Heritage::Zechi,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Heritage::Aphlian => "Aphlian",
            Heritage::Maphlian => "Maphlian",
            Heritage::Shentzi => "Shentzi",
            Heritage::Ptormic => "Ptormic",
            Heritage::Vhinhili => "Vhinhili",
            Heritage::Yhlgori => "Yhlgori",
            Heritage::Yhlmahni => "Yhlmahni",
            Heritage::Theylix => "Theylix",
            Heritage::Zechi => "Zechi",
        }
    }
}

/// A birth sign. The Akstada is a deck of twenty-one constellation cards,
/// and a person is born under one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Akstada {
    Thief,
    Forgotten,
    Harbinger,
    Raven,
    Crow,
    BloodSage,
    /// The notes also spell this Chizel.
    Chisel,
    Dragon,
    Lamb,
    Wretched,
    Vagybonde,
    Pylgrym,
    Wraith,
    WillowMan,
    Wall,
    Flame,
    Sprait,
    Bastion,
    Acolyte,
    Fox,
    Hare,
}

impl Akstada {
    pub const ALL: [Akstada; 21] = [
        Akstada::Thief,
        Akstada::Forgotten,
        Akstada::Harbinger,
        Akstada::Raven,
        Akstada::Crow,
        Akstada::BloodSage,
        Akstada::Chisel,
        Akstada::Dragon,
        Akstada::Lamb,
        Akstada::Wretched,
        Akstada::Vagybonde,
        Akstada::Pylgrym,
        Akstada::Wraith,
        Akstada::WillowMan,
        Akstada::Wall,
        Akstada::Flame,
        Akstada::Sprait,
        Akstada::Bastion,
        Akstada::Acolyte,
        Akstada::Fox,
        Akstada::Hare,
    ];

    /// The Akstada's name in data files, such as the constellations file.
    pub fn key(self) -> &'static str {
        match self {
            Akstada::Thief => "Thief",
            Akstada::Forgotten => "Forgotten",
            Akstada::Harbinger => "Harbinger",
            Akstada::Raven => "Raven",
            Akstada::Crow => "Crow",
            Akstada::BloodSage => "BloodSage",
            Akstada::Chisel => "Chisel",
            Akstada::Dragon => "Dragon",
            Akstada::Lamb => "Lamb",
            Akstada::Wretched => "Wretched",
            Akstada::Vagybonde => "Vagybonde",
            Akstada::Pylgrym => "Pylgrym",
            Akstada::Wraith => "Wraith",
            Akstada::WillowMan => "WillowMan",
            Akstada::Wall => "Wall",
            Akstada::Flame => "Flame",
            Akstada::Sprait => "Sprait",
            Akstada::Bastion => "Bastion",
            Akstada::Acolyte => "Acolyte",
            Akstada::Fox => "Fox",
            Akstada::Hare => "Hare",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Akstada::Thief => "the Thief",
            Akstada::Forgotten => "the Forgotten",
            Akstada::Harbinger => "the Harbinger",
            Akstada::Raven => "the Raven",
            Akstada::Crow => "the Crow",
            Akstada::BloodSage => "the Blood Sage",
            Akstada::Chisel => "the Chisel",
            Akstada::Dragon => "the Dragon",
            Akstada::Lamb => "the Lamb",
            Akstada::Wretched => "the Wretched",
            Akstada::Vagybonde => "the Vagybonde",
            Akstada::Pylgrym => "the Pylgrym",
            Akstada::Wraith => "the Wraith",
            Akstada::WillowMan => "the Willow Man",
            Akstada::Wall => "the Wall",
            Akstada::Flame => "the Flame",
            Akstada::Sprait => "the Sprait",
            Akstada::Bastion => "the Bastion",
            Akstada::Acolyte => "the Acolyte",
            Akstada::Fox => "the Fox",
            Akstada::Hare => "the Hare",
        }
    }
}

/// A tongue the character can speak.
///
/// Vinhili is the mountain dialects; the people who speak them are the
/// Vhinhili. Old Shentz and Shentz are the two ages of the valley's tongue.
///
/// Ecumene is not here: it is a successor to Yhlgori that forms after the
/// game's events (Casimir, 22 Dec 2026). A save or replay from before that
/// ruling still names it, and reads it as Yhlgori.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub enum Tongue {
    Aphlian,
    Maphlian,
    Shentz,
    OldShentz,
    Ptormyk,
    Vinhili,
    #[serde(alias = "Ecumene")]
    Yhlgori,
    Koloudian,
    Kamloran,
}

impl Tongue {
    pub const ALL: [Tongue; 9] = [
        Tongue::Aphlian,
        Tongue::Maphlian,
        Tongue::Shentz,
        Tongue::OldShentz,
        Tongue::Ptormyk,
        Tongue::Vinhili,
        Tongue::Yhlgori,
        Tongue::Koloudian,
        Tongue::Kamloran,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tongue::Aphlian => "Aphlian",
            Tongue::Maphlian => "Maphlian",
            Tongue::Shentz => "Shentz",
            Tongue::OldShentz => "Old Shentz",
            Tongue::Ptormyk => "Ptormyk",
            Tongue::Vinhili => "Vinhili",
            Tongue::Yhlgori => "Yhlgori",
            Tongue::Koloudian => "Koloudian",
            Tongue::Kamloran => "Kamloran",
        }
    }
}

/// Drops every repeat of a tongue, keeping the first. A save or replay that
/// listed both Yhlgori and Ecumene reads as Yhlgori twice; this makes it once.
pub(crate) fn drop_repeated_tongues(tongues: &mut Vec<Tongue>) {
    let mut seen = Vec::new();
    tongues.retain(|tongue| {
        let new = !seen.contains(tongue);
        seen.push(*tongue);
        new
    });
}

/// Whether the character is the player or an NPC. A follower is an NPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Player,
    /// `follower` is true once this NPC travels in the player's service.
    /// `attitude` is their personal stance toward the player, from 0 to 100.
    /// Together with their faction's hostility index it gives their
    /// friendliness; see [`crate::npc`].
    Npc {
        follower: bool,
        #[serde(default = "base_attitude")]
        attitude: u32,
    },
}

fn base_attitude() -> u32 {
    BASE_ATTITUDE
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Player => "player",
            Role::Npc { .. } => "npc",
        }
    }

    pub fn is_player(self) -> bool {
        matches!(self, Role::Player)
    }

    pub fn is_follower(self) -> bool {
        matches!(self, Role::Npc { follower: true, .. })
    }

    /// The NPC's attitude toward the player. The player has none.
    pub fn attitude(self) -> Option<u32> {
        match self {
            Role::Npc { attitude, .. } => Some(attitude),
            Role::Player => None,
        }
    }
}

/// Weight of one food, water or wood, and of goods that say nothing of it.
/// Coins weigh nothing ([`Item::load`]).
pub const SUPPLY_WEIGHT: u32 = 1;
/// What one food, water or wood is worth, in copper. Nothing reads this yet.
/// A coin is worth its [`ItemType::coin_value`].
pub const SUPPLY_VALUE: u32 = 1;
/// How much use one food, water, wood or copper has left. Nothing reads this yet.
pub const SUPPLY_DURABILITY: u32 = 1;

fn supply_weight() -> u32 {
    SUPPLY_WEIGHT
}

fn supply_value() -> u32 {
    SUPPLY_VALUE
}

fn supply_durability() -> u32 {
    SUPPLY_DURABILITY
}

/// The stats of one character.
///
/// Health, fatigue, resilience and level start at the `BASE_` values. A data
/// file may set them to something else; omitting them keeps the base.
/// Vitality, willpower and fortitude are not stored. Each is the integer
/// floor of the square root of the product of two of those body stats.
/// An effect may add vitality after that floor, or raise the maximum
/// resilience, without changing the two stats the floor was taken from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Character {
    /// Player, or an NPC who may also be a follower.
    pub role: Role,
    pub age: u32,
    /// Not set for people written before the field existed, and nothing
    /// guesses it for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sex: Option<Sex>,
    pub blood: Blood,
    pub heritage: Heritage,
    pub akstada: Akstada,
    /// How much harm the body can still take. A new character starts at
    /// [`BASE_HEALTH`]. A used or consumed restore never raises it above
    /// [`Character::max_health`], which open wounds lower.
    #[serde(default = "base_health")]
    pub health: u32,
    /// How much road the body has left in it, in whole points. A new
    /// character starts at [`BASE_FATIGUE`], and rest never raises it above
    /// that. Travel spends it by the game minute (see [`crate::fatigue`]).
    /// Camping on the road and a night at an inn or residence restore some.
    #[serde(default = "base_fatigue")]
    pub fatigue: u32,
    /// Fatigue already spent toward the next whole point, in
    /// [`crate::FATIGUE_UNITS_PER_POINT`]ths of a point.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fatigue_carry: u32,
    /// Set when travel has left fatigue below 50. While it is set,
    /// camping on the road will not raise fatigue above 50. A night at an
    /// inn or a residence clears it.
    #[serde(default)]
    pub road_rest_debt: bool,
    /// How well the character weathers what the road does to them. A new
    /// character starts at [`BASE_RESILIENCE`]. This is the current value.
    /// [`Character::max_resilience`] is how high it can sit.
    #[serde(default = "base_resilience")]
    pub resilience: u32,
    /// Stored maximum resilience, before equipment and inventory effects.
    /// A new character starts at [`BASE_RESILIENCE`]. A used or consumed
    /// effect can raise it. Omitting it in a data file keeps the base.
    #[serde(default = "base_resilience")]
    pub resilience_max: u32,
    /// Vitality added by a used or consumed effect. Equipment and inventory
    /// vitality is computed, not stored here.
    #[serde(default)]
    pub vitality_bonus: u32,
    /// Tongues the character speaks fluently, at level 6, with no repeats.
    /// [`Character::tongue_level`] says how well any tongue is held.
    pub tongues: Vec<Tongue>,
    /// Tongues they have learned some of, none of them in
    /// [`Character::tongues`] ([`crate::tongues`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub learning: Vec<Learning>,
    /// Tongues they are a Scholar of, at level 7, each also one of
    /// [`Character::tongues`] ([`crate::library`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scholar: Vec<Tongue>,
    /// The last day they had a lesson in a tongue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studied_on: Option<Date>,
    /// The life before the road. There is no closed list of backgrounds yet,
    /// so this is plain text.
    pub background: String,
    /// The faction this character belongs to first.
    #[serde(default = "default_primary")]
    pub primary: FactionId,
    /// Further factions, not repeating [`Character::primary`]. A follower
    /// carries the Player faction here unless it is already their primary.
    #[serde(default)]
    pub secondary: Vec<FactionId>,
    #[serde(default = "base_level")]
    pub level: u32,
    /// What this person has done for the first time, oldest first
    /// ([`crate::deeds`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deeds: Vec<DeedDone>,
    /// How many of those deeds have already paid for a level. Someone who
    /// starts above level 1 starts with none done and none spent, and their
    /// next level costs what it costs anyone.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub deeds_spent: u32,
    /// The ranks of each skill held ([`crate::skills`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skills: BTreeMap<Skill, u32>,
    /// The pack. Equipped items are not in this list.
    #[serde(default)]
    pub inventory: Vec<Item>,
    /// Items worn in slots. Each slot holds one item. Nothing here is counted
    /// as carried.
    #[serde(default)]
    pub equipped: Vec<Equipped>,
    /// Open wounds from fights, oldest first ([`crate::combat::Wound`]).
    /// Each lowers [`Character::max_health`] until it heals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wounds: Vec<Wound>,
    /// The Beyond they worship, by whose custom they want to be laid to rest
    /// ([`crate::burial::custom`]). `None` when nothing says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worships: Option<crate::favor::Beyond>,
    /// Knows the litany, so can speak a rite ([`crate::rites`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub litany: bool,
    /// The spirits whose names the character knows, with no repeats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spirit_names: Vec<MobId>,
}

fn base_health() -> u32 {
    BASE_HEALTH
}
fn is_zero(value: &u32) -> bool {
    *value == 0
}
fn base_fatigue() -> u32 {
    BASE_FATIGUE
}
fn base_resilience() -> u32 {
    BASE_RESILIENCE
}
fn base_level() -> u32 {
    BASE_LEVEL
}
fn default_primary() -> FactionId {
    FactionId::PLAYER
}

/// Integer floor of `sqrt(x * y)`. The product is widened so two large
/// stats cannot overflow a `u32`.
fn floor_sqrt_product(x: u32, y: u32) -> u32 {
    let product = u64::from(x) * u64::from(y);
    // `sqrt(u32::MAX * u32::MAX)` is `u32::MAX`, so the root fits.
    product.isqrt() as u32
}

/// Who a new character is: the fields [`Character::new`] takes, named so a
/// call site cannot swap two of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCharacter {
    pub role: Role,
    pub age: u32,
    pub sex: Option<Sex>,
    pub blood: Blood,
    pub heritage: Heritage,
    pub akstada: Akstada,
    pub tongues: Vec<Tongue>,
    pub background: String,
    pub primary: FactionId,
    pub secondary: Vec<FactionId>,
}

impl Character {
    /// Every wound closed, and health, fatigue and resilience full.
    pub fn rest_fully(&mut self) {
        self.wounds.clear();
        self.health = self.max_health();
        self.fatigue = BASE_FATIGUE;
        self.fatigue_carry = 0;
        self.road_rest_debt = false;
        self.resilience = self.max_resilience();
    }

    /// A new character at full health, fatigue and resilience, level 1,
    /// carrying nothing.
    pub fn new(who: NewCharacter) -> Result<Character, SheetError> {
        let NewCharacter {
            role,
            age,
            sex,
            blood,
            heritage,
            akstada,
            tongues,
            background,
            primary,
            secondary,
        } = who;
        let mut sheet = Character {
            role,
            age,
            sex,
            blood,
            heritage,
            akstada,
            health: base_health(),
            fatigue: base_fatigue(),
            fatigue_carry: 0,
            road_rest_debt: false,
            resilience: base_resilience(),
            resilience_max: base_resilience(),
            vitality_bonus: 0,
            tongues,
            learning: Vec::new(),
            scholar: Vec::new(),
            studied_on: None,
            background,
            primary,
            secondary,
            level: base_level(),
            deeds: Vec::new(),
            deeds_spent: 0,
            skills: BTreeMap::new(),
            inventory: Vec::new(),
            equipped: Vec::new(),
            wounds: Vec::new(),
            worships: None,
            litany: false,
            spirit_names: Vec::new(),
        };
        sheet.adopt_player_faction();
        sheet.check()?;
        Ok(sheet)
    }

    /// Reports the first thing wrong with the sheet.
    pub fn check(&self) -> Result<(), SheetError> {
        if self.role.is_player() && !(MIN_AGE..=MAX_AGE).contains(&self.age) {
            return Err(SheetError::AgeOutOfRange(self.age));
        }
        if self.tongues.is_empty() {
            return Err(SheetError::NoTongue);
        }
        let mut seen_tongues: Vec<Tongue> = Vec::new();
        for tongue in &self.tongues {
            if seen_tongues.contains(tongue) {
                return Err(SheetError::DuplicateTongue(*tongue));
            }
            seen_tongues.push(*tongue);
        }
        for entry in &self.learning {
            if seen_tongues.contains(&entry.tongue) {
                return Err(SheetError::DuplicateTongue(entry.tongue));
            }
            if !(1..100).contains(&entry.learned) {
                return Err(SheetError::LearnedOutOfRange(entry.tongue, entry.learned));
            }
            seen_tongues.push(entry.tongue);
        }
        for tongue in &self.scholar {
            if !self.tongues.contains(tongue) {
                return Err(SheetError::ScholarNotFluent(*tongue));
            }
        }
        for (skill, rank) in &self.skills {
            if !(1..=MAX_RANK).contains(rank) {
                return Err(SheetError::RankOutOfRange(*skill, *rank));
            }
        }
        if self.background.trim().is_empty() {
            return Err(SheetError::BlankBackground);
        }
        for (index, name) in self.spirit_names.iter().enumerate() {
            if !is_spirit(name) {
                return Err(SheetError::NotASpirit(name.clone()));
            }
            if self.spirit_names[..index].contains(name) {
                return Err(SheetError::DuplicateSpiritName(name.clone()));
            }
        }
        let mut seen_items: Vec<&Item> = Vec::new();
        for item in &self.inventory {
            item.check_pack()?;
            if seen_items.iter().any(|held| held.stacks_with(item)) {
                return Err(SheetError::DuplicateItem(item.name.clone()));
            }
            seen_items.push(item);
        }
        let mut seen_slots: Vec<EquipSlot> = Vec::new();
        for worn in &self.equipped {
            if worn.item.name.trim().is_empty() {
                return Err(SheetError::BlankItem);
            }
            if worn.item.count != 1 {
                return Err(SheetError::EquippedCount(worn.item.name.clone()));
            }
            match worn.item.slot {
                Some(fits) if fits == worn.slot => {}
                _ => {
                    return Err(SheetError::ItemDoesNotFit {
                        item: worn.item.name.clone(),
                        slot: worn.slot,
                    })
                }
            }
            if seen_slots.contains(&worn.slot) {
                return Err(SheetError::DuplicateSlot(worn.slot));
            }
            seen_slots.push(worn.slot);
        }
        if let Some(attitude) = self.role.attitude() {
            if !(MIN_ATTITUDE..=MAX_ATTITUDE).contains(&attitude) {
                return Err(SheetError::AttitudeOutOfRange(attitude));
            }
        }
        let mut seen = vec![&self.primary];
        for faction in &self.secondary {
            if seen.contains(&faction) {
                return Err(SheetError::FactionRepeated(faction.clone()));
            }
            seen.push(faction);
        }
        if self.role.is_follower() && !self.belongs_to(&FactionId::PLAYER) {
            return Err(SheetError::FollowerWithoutPlayerFaction);
        }
        Ok(())
    }

    /// Vitality, from health and fatigue: `floor(sqrt(health * fatigue))`,
    /// plus vitality from effects.
    ///
    /// Health 100 and fatigue 100 is 100 before any effect. An equipment or
    /// inventory effect adds its vitality after that floor, and only while
    /// the effect is in force. It does not change health or fatigue. A used
    /// or consumed effect adds to [`Character::vitality_bonus`] and stays.
    pub fn vitality(&self) -> u32 {
        let passive = self.passive();
        floor_sqrt_product(self.health, self.fatigue)
            .saturating_add(self.vitality_bonus)
            .saturating_add(passive.vitality)
    }

    /// The maximum resilience: the stored maximum, plus equipment and
    /// inventory effects that are in force now.
    ///
    /// Raising the maximum does not change [`Character::resilience`].
    pub fn max_resilience(&self) -> u32 {
        self.resilience_max
            .saturating_add(self.passive().max_resilience)
    }

    /// The most stored health the body can hold: [`BASE_HEALTH`] less what
    /// open wounds take ([`crate::combat::Severity::penalty`]), but never
    /// below [`crate::combat::MIN_MAX_HEALTH`].
    pub fn max_health(&self) -> u32 {
        let penalty: u32 = self.wounds.iter().map(|w| w.severity.penalty()).sum();
        BASE_HEALTH
            .saturating_sub(penalty)
            .max(crate::combat::MIN_MAX_HEALTH)
    }

    /// Stored health plus any equipment or inventory effect that restores
    /// health while it is in force. The stored health is left as it is.
    pub fn effective_health(&self) -> u32 {
        self.health.saturating_add(self.passive().health)
    }

    /// The item worn in `slot`, if any.
    pub fn in_slot(&self, slot: EquipSlot) -> Option<&Item> {
        self.equipped
            .iter()
            .find(|worn| worn.slot == slot)
            .map(|worn| &worn.item)
    }

    /// Equipment and inventory effects that are in force, counted once per
    /// item in a stack.
    fn passive(&self) -> Passive {
        let mut passive = Passive::default();
        for item in &self.inventory {
            passive.add(item, EffectKind::Inventory);
        }
        for worn in &self.equipped {
            passive.add(&worn.item, EffectKind::Equipment);
        }
        passive
    }

    /// Applies a used or consumed payload to the stored stats.
    pub(crate) fn apply_instant(&mut self, payload: EffectPayload) {
        match payload {
            EffectPayload::RestoreHealth { amount } => {
                self.health = self.health.saturating_add(amount).min(self.max_health());
            }
            EffectPayload::RaiseMaxResilience { amount } => {
                self.resilience_max = self.resilience_max.saturating_add(amount);
            }
            EffectPayload::AddVitality { amount } => {
                self.vitality_bonus = self.vitality_bonus.saturating_add(amount);
            }
            // The world learns it; the sheet does not change.
            EffectPayload::Reveal(_) => {}
            // Fight numbers: only worn ones count, and only in a fight.
            EffectPayload::Weapon(_) | EffectPayload::Armour { .. } | EffectPayload::SpiritBane => {
            }
        }
    }

    /// Willpower, from fatigue and resilience: `floor(sqrt(fatigue * resilience))`.
    ///
    /// Fatigue 50 and resilience 110 is 74. Computed from the sheet, not stored.
    pub fn willpower(&self) -> u32 {
        floor_sqrt_product(self.fatigue, self.resilience)
    }

    /// Fortitude, from resilience and health: `floor(sqrt(resilience * health))`.
    ///
    /// Computed from the sheet, not stored.
    pub fn fortitude(&self) -> u32 {
        floor_sqrt_product(self.resilience, self.health)
    }

    /// True when the faction is this character's primary or one of their
    /// secondaries.
    pub fn belongs_to(&self, faction: &FactionId) -> bool {
        &self.primary == faction || self.secondary.contains(faction)
    }

    /// Gives a follower the Player faction as a secondary, unless they
    /// already belong to it.
    pub fn adopt_player_faction(&mut self) {
        if self.role.is_follower() && !self.belongs_to(&FactionId::PLAYER) {
            self.secondary.push(FactionId::PLAYER);
        }
    }

    /// The primary faction's name, from the world's faction table.
    pub fn faction_label(&self, world: &World) -> String {
        world.faction_name(&self.primary)
    }

    /// The secondary factions' names, in the order they were taken.
    pub fn secondary_list(&self, world: &World) -> String {
        self.secondary
            .iter()
            .map(|faction| world.faction_name(faction))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Every tongue held only in part, by study or through a linked one, with
    /// its level, as a single line. Those at level 0 are left out.
    pub fn partial_tongue_list(&self) -> String {
        Tongue::ALL
            .into_iter()
            .filter(|tongue| !self.tongues.contains(tongue))
            .map(|tongue| (tongue, self.tongue_level(tongue)))
            .filter(|(_, level)| *level > 0)
            .map(|(tongue, level)| format!("{} ({})", tongue.name(), level_name(level)))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The fluent tongues as a single line, in the order they are known.
    pub fn tongue_list(&self) -> String {
        self.tongues
            .iter()
            .map(|tongue| tongue.name())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The spirits known by name as a single line, in the order learned.
    pub fn spirit_name_list(&self) -> String {
        self.spirit_names
            .iter()
            .map(MobId::name)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Learns the litany, and with it the names it speaks.
    pub fn learn_litany(&mut self) {
        self.litany = true;
        for name in &litany().names {
            self.learn_spirit_name(name.clone());
        }
    }

    /// Learns a spirit's name, once.
    pub fn learn_spirit_name(&mut self, name: MobId) {
        if !self.spirit_names.contains(&name) {
            self.spirit_names.push(name);
        }
    }

    /// Adds `item` to the inventory. A stack of the same supply, or goods of
    /// the same name, grows by `count`. A count of zero adds nothing.
    /// Weight, value, durability and rarity stay as the stack already stored them.
    pub fn carry(&mut self, item: Item) {
        if item.count == 0 {
            return;
        }
        if let Some(stack) = self
            .inventory
            .iter_mut()
            .find(|held| held.stacks_with(&item))
        {
            stack.count = stack.count.saturating_add(item.count);
        } else {
            self.inventory.push(item);
        }
    }

    /// Removes up to `count` of `item_type`. Returns how many were removed.
    /// A stack that reaches zero is dropped. Worn items are not taken.
    pub fn take(&mut self, item_type: ItemType, count: u32) -> u32 {
        let mut taken = 0;
        while let Some(items) = self.take_up_to(item_type, count - taken) {
            taken += items.count;
        }
        taken
    }

    /// Removes up to `count` of the first stack of `item_type` from the pack,
    /// in one step however many that is. The returned item holds how many
    /// were removed, never zero, and the stack's effects.
    pub(crate) fn take_up_to(&mut self, item_type: ItemType, count: u32) -> Option<Item> {
        if count == 0 {
            return None;
        }
        let pos = self
            .inventory
            .iter()
            .position(|item| item.item_type == item_type && item.count > 0)?;
        Some(self.split_off(pos, count))
    }

    /// Removes one item of this name from the pack. Worn items are not taken.
    pub(crate) fn take_named(&mut self, name: &str) -> Option<Item> {
        let pos = self
            .inventory
            .iter()
            .position(|item| item.name == name && item.count > 0)?;
        Some(self.split_off(pos, 1))
    }

    /// Takes up to `count` from the stack at `pos`. The caller has found `pos`.
    fn split_off(&mut self, pos: usize, count: u32) -> Item {
        let mut taken = self.inventory[pos].clone();
        taken.count = count.min(taken.count);
        if self.inventory[pos].count == taken.count {
            self.inventory.remove(pos);
        } else {
            self.inventory[pos].count -= taken.count;
        }
        taken
    }

    /// How many of `item_type` are carried in the pack. Worn items are not
    /// counted.
    pub fn holding(&self, item_type: ItemType) -> u32 {
        self.inventory
            .iter()
            .filter(|item| item.item_type == item_type)
            .fold(0, |sum, item| sum.saturating_add(item.count))
    }

    /// What every coin in the pack is worth together, in copper. Stops at
    /// [`u32::MAX`].
    pub fn purse(&self) -> u32 {
        ItemType::COINS.into_iter().fold(0, |sum, coin| {
            let worth = coin.coin_value().unwrap_or(0);
            sum.saturating_add(self.holding(coin).saturating_mul(worth))
        })
    }

    /// How many goods of this name are carried in the pack. Worn items are
    /// not counted. Supplies are not goods.
    pub fn holding_goods(&self, name: &str) -> u32 {
        self.inventory
            .iter()
            .find(|item| item.item_type == ItemType::Goods && item.name == name)
            .map_or(0, |item| item.count)
    }
}

/// Equipment and inventory bonuses that are in force.
#[derive(Clone, Copy, Debug, Default)]
struct Passive {
    health: u32,
    max_resilience: u32,
    vitality: u32,
}

impl Passive {
    fn add(&mut self, item: &Item, kind: EffectKind) {
        for effect in item.effects.iter().filter(|effect| effect.kind == kind) {
            let amount = match effect.payload {
                EffectPayload::RestoreHealth { amount }
                | EffectPayload::RaiseMaxResilience { amount }
                | EffectPayload::AddVitality { amount } => amount,
                // A reveal is never in force: it fires once, when used or
                // consumed.
                EffectPayload::Reveal(_) => continue,
                // Weapons and armour change no stat outside a fight; the
                // fight reads them itself (crate::combat::Combatant).
                EffectPayload::Weapon(_)
                | EffectPayload::Armour { .. }
                | EffectPayload::SpiritBane => continue,
            };
            let amount = amount.saturating_mul(item.count);
            match effect.payload {
                EffectPayload::RestoreHealth { .. } => {
                    self.health = self.health.saturating_add(amount);
                }
                EffectPayload::RaiseMaxResilience { .. } => {
                    self.max_resilience = self.max_resilience.saturating_add(amount);
                }
                EffectPayload::AddVitality { .. } => {
                    self.vitality = self.vitality.saturating_add(amount);
                }
                EffectPayload::Reveal(_)
                | EffectPayload::Weapon(_)
                | EffectPayload::Armour { .. }
                | EffectPayload::SpiritBane => {}
            }
        }
    }
}
