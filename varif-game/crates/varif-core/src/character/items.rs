//! Items: rarity, item types, equip slots, effects, and the item record.

use super::*;
use crate::skills::{Skill, MAX_RANK};

/// How rare an item is. The levels run from Basic to Apocryphal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rarity {
    #[default]
    Basic,
    Common,
    Notable,
    Great,
    Legendary,
    Mythic,
    Apocryphal,
}

impl Rarity {
    pub const ALL: [Rarity; 7] = [
        Rarity::Basic,
        Rarity::Common,
        Rarity::Notable,
        Rarity::Great,
        Rarity::Legendary,
        Rarity::Mythic,
        Rarity::Apocryphal,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Rarity::Basic => "Basic",
            Rarity::Common => "Common",
            Rarity::Notable => "Notable",
            Rarity::Great => "Great",
            Rarity::Legendary => "Legendary",
            Rarity::Mythic => "Mythic",
            Rarity::Apocryphal => "Apocryphal",
        }
    }
}

/// What a stack is. Food, water, wood and the coins are the supplies. Anything
/// else is goods. Goods may name one equipment slot they fit.
///
/// The dainus is a unit of account worth one silver, not a coin, so it has no
/// type here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemType {
    Food,
    Water,
    Wood,
    Copper,
    Silver,
    Gold,
    WhiteGold,
    Goods,
}

impl ItemType {
    pub const ALL: [ItemType; 8] = [
        ItemType::Food,
        ItemType::Water,
        ItemType::Wood,
        ItemType::Copper,
        ItemType::Silver,
        ItemType::Gold,
        ItemType::WhiteGold,
        ItemType::Goods,
    ];

    /// The coins, from the least to the most valuable. Each is worth a whole
    /// number of the one before it.
    pub const COINS: [ItemType; 4] = [
        ItemType::Copper,
        ItemType::Silver,
        ItemType::Gold,
        ItemType::WhiteGold,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ItemType::Food => "Food",
            ItemType::Water => "Water",
            ItemType::Wood => "Wood",
            ItemType::Copper => "Copper",
            ItemType::Silver => "Silver",
            ItemType::Gold => "Gold",
            ItemType::WhiteGold => "White gold",
            ItemType::Goods => "Goods",
        }
    }

    /// What one coin of this type is worth, in copper: a quarter of a day's
    /// wage, a week's, a month's and a year's. `None` for anything but a coin.
    pub fn coin_value(self) -> Option<u32> {
        match self {
            ItemType::Copper => Some(1),
            ItemType::Silver => Some(20),
            ItemType::Gold => Some(200),
            ItemType::WhiteGold => Some(1_600),
            ItemType::Food | ItemType::Water | ItemType::Wood | ItemType::Goods => None,
        }
    }

    /// True for the supplies, coins included. They stack by type. Goods are
    /// not spent by camp or an inn.
    pub fn is_supply(self) -> bool {
        self != ItemType::Goods
    }
}

/// `copper` as the fewest coins, from the most valuable down. A coin that is
/// not needed is left out.
pub(crate) fn fewest_coins(copper: u32) -> Vec<(ItemType, u32)> {
    let mut left = copper;
    let mut coins = Vec::new();
    for coin in ItemType::COINS.into_iter().rev() {
        let worth = coin.coin_value().expect("every coin has a value");
        if left >= worth {
            coins.push((coin, left / worth));
            left %= worth;
        }
    }
    coins
}

/// Where one item can be worn. A character has one of each, and each holds
/// one item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EquipSlot {
    Shoes,
    Legs,
    Body,
    Arms,
    Gloves,
    Head,
    Back,
    MainHand,
    OffHand,
    Robes,
    Neck,
}

impl EquipSlot {
    pub const ALL: [EquipSlot; 11] = [
        EquipSlot::Shoes,
        EquipSlot::Legs,
        EquipSlot::Body,
        EquipSlot::Arms,
        EquipSlot::Gloves,
        EquipSlot::Head,
        EquipSlot::Back,
        EquipSlot::MainHand,
        EquipSlot::OffHand,
        EquipSlot::Robes,
        EquipSlot::Neck,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EquipSlot::Shoes => "shoes",
            EquipSlot::Legs => "legs",
            EquipSlot::Body => "body",
            EquipSlot::Arms => "arms",
            EquipSlot::Gloves => "gloves",
            EquipSlot::Head => "head",
            EquipSlot::Back => "back",
            EquipSlot::MainHand => "main hand",
            EquipSlot::OffHand => "off hand",
            EquipSlot::Robes => "robes",
            EquipSlot::Neck => "neck",
        }
    }

    /// Reads a slot name. "main-hand" and "main hand" are the main hand.
    pub fn from_name(text: &str) -> Option<EquipSlot> {
        let text = text.trim().to_lowercase().replace('-', " ");
        match text.as_str() {
            "shoes" => Some(EquipSlot::Shoes),
            "legs" => Some(EquipSlot::Legs),
            "body" => Some(EquipSlot::Body),
            "arms" => Some(EquipSlot::Arms),
            "gloves" => Some(EquipSlot::Gloves),
            "head" => Some(EquipSlot::Head),
            "back" => Some(EquipSlot::Back),
            "main" | "main hand" | "mainhand" => Some(EquipSlot::MainHand),
            "off" | "off hand" | "offhand" => Some(EquipSlot::OffHand),
            "robes" => Some(EquipSlot::Robes),
            "neck" => Some(EquipSlot::Neck),
            _ => None,
        }
    }
}

impl fmt::Display for EquipSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// When an [`Effect`] applies.
///
/// Equipment and inventory effects stay in force while their condition
/// holds. Use and consumed effects happen once, when the item is used or
/// consumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectKind {
    /// In force while the item is worn in its slot.
    Equipment,
    /// In force while the item is carried in the pack, and not while it is worn.
    Inventory,
    /// Happens when the item is used. The item stays in the pack.
    Use,
    /// Happens when the item is consumed.
    Consumed,
}

impl EffectKind {
    pub fn name(self) -> &'static str {
        match self {
            EffectKind::Equipment => "equipped",
            EffectKind::Inventory => "carried",
            EffectKind::Use => "used",
            EffectKind::Consumed => "consumed",
        }
    }
}

/// What an [`Effect`] does. This is a closed list: there is no script.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectPayload {
    /// Adds health. A used or consumed effect adds it to the stored health,
    /// and never past [`BASE_HEALTH`]. An equipment or inventory effect adds
    /// it only while that effect is in force, and leaves the stored health
    /// alone.
    RestoreHealth { amount: u32 },
    /// Raises the maximum resilience. A used or consumed effect raises the
    /// stored maximum. An equipment or inventory effect adds to the maximum
    /// only while that effect is in force.
    RaiseMaxResilience { amount: u32 },
    /// Adds vitality after `floor(sqrt(health * fatigue))`. It does not
    /// change health or fatigue. A used or consumed effect keeps the bonus.
    /// An equipment or inventory effect adds it only while that effect is in
    /// force.
    AddVitality { amount: u32 },
    /// Reveals a crossing or an area of the map to the player
    /// ([`crate::knowledge`]). Only a used or consumed reveal does
    /// anything; as an equipment or carried effect it is ignored.
    Reveal(Knowledge),
    /// A weapon's numbers: damage from `min` to `max`, its reach band and
    /// its kind ([`crate::combat::Weapon`]). Only an equipment effect in the
    /// main or off hand does anything, in a fight.
    Weapon(Weapon),
    /// Takes `reduce` off every hit taken in a fight. Only an equipment
    /// effect does anything.
    Armour { reduce: u32 },
    /// A special item against spirits (combat spec 9, C7): the wearer's
    /// weapon strikes harm a wraith, which ordinary weapons pass through,
    /// and a blow that brings a spirit down banishes it. Only an
    /// equipment effect does anything. Which items carry it is open
    /// (Kraiaghautz, the spirit killer, is a candidate, for Casimir and
    /// Zeno).
    SpiritBane,
}

impl EffectPayload {
    /// A short description of the payload, for a host to show.
    pub fn note(&self) -> String {
        match self {
            EffectPayload::RestoreHealth { amount } => format!("restores {amount} health"),
            EffectPayload::RaiseMaxResilience { amount } => {
                format!("raises max resilience by {amount}")
            }
            EffectPayload::AddVitality { amount } => format!("adds {amount} vitality"),
            EffectPayload::Reveal(knowledge) => format!("reveals {}", knowledge.note()),
            EffectPayload::Weapon(weapon) => format!(
                "a {:?} weapon, {} to {} damage, reach {:?}",
                weapon.kind, weapon.min, weapon.max, weapon.reach
            ),
            EffectPayload::Armour { reduce } => format!("armour, takes {reduce} off each hit"),
            EffectPayload::SpiritBane => "harms spirits".to_string(),
        }
    }
}

/// One effect on an item. An item may carry several.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    pub payload: EffectPayload,
}

/// One item worn in a slot. It is not in the pack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Equipped {
    pub slot: EquipSlot,
    pub item: Item,
}

/// One stack in an inventory.
///
/// `count` is how many are carried, and it is the only field a rule spends.
/// Two supplies of the same [`ItemType`] are one stack. Two goods are one
/// stack when the name matches, and weapons when they are as worn too.
/// Effects are stored on the stack and saved with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    #[serde(rename = "type")]
    pub item_type: ItemType,
    /// How heavy one of the stack is. [`Item::load`] is what the party
    /// carries of it.
    #[serde(default = "supply_weight")]
    pub weight: u32,
    /// What one of the stack is worth, in copper. Paying with coins reads
    /// [`ItemType::coin_value`] instead.
    #[serde(default = "supply_value")]
    pub value: u32,
    /// How many are carried. Spending takes from this.
    pub count: u32,
    /// How much use one of the stack has left. For a weapon, the hits it can
    /// still land before it is worn out ([`Item::condition`]); nothing else
    /// wears.
    #[serde(default = "supply_durability")]
    pub durability: u32,
    /// How rare one of the stack is. Food, water, wood and copper start at
    /// [`Rarity::Basic`]. A weapon's is its tier ([`crate::arms`]).
    #[serde(default)]
    pub rarity: Rarity,
    /// The only slot this item fits. `None` means it cannot be equipped.
    #[serde(default)]
    pub slot: Option<EquipSlot>,
    /// Effects stored on the item. Empty when it has none.
    #[serde(default)]
    pub effects: Vec<Effect>,
    /// It has a part in a story, such as a letter to carry, so no merchant
    /// takes it ([`crate::trade`]). Written only when set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub story: bool,
}

impl Item {
    /// Reports what is wrong with the stack as something carried in a pack:
    /// it needs a name and at least one of it.
    pub fn check_pack(&self) -> Result<(), SheetError> {
        if self.name.trim().is_empty() {
            return Err(SheetError::BlankItem);
        }
        if self.count == 0 {
            return Err(SheetError::EmptyStack(self.name.clone()));
        }
        Ok(())
    }

    /// A supply stack with the placeholder weight, value and durability,
    /// at [`Rarity::Basic`]. A coin has its [`ItemType::coin_value`].
    pub fn supply(item_type: ItemType, count: u32) -> Item {
        Item {
            name: item_type.label().to_string(),
            item_type,
            weight: SUPPLY_WEIGHT,
            value: item_type.coin_value().unwrap_or(SUPPLY_VALUE),
            count,
            durability: SUPPLY_DURABILITY,
            rarity: Rarity::Basic,
            slot: None,
            effects: Vec::new(),
            story: false,
        }
    }

    /// Something that is not a supply. The name is its identity.
    /// Rarity starts at [`Rarity::Basic`].
    pub fn goods(name: impl Into<String>, count: u32) -> Item {
        Item {
            name: name.into(),
            item_type: ItemType::Goods,
            weight: SUPPLY_WEIGHT,
            value: SUPPLY_VALUE,
            count,
            durability: SUPPLY_DURABILITY,
            rarity: Rarity::Basic,
            slot: None,
            effects: Vec::new(),
            story: false,
        }
    }

    /// What carrying the whole stack weighs. Coins and story items weigh
    /// nothing.
    pub fn load(&self) -> u32 {
        if self.story || self.item_type.coin_value().is_some() {
            0
        } else {
            self.weight.saturating_mul(self.count)
        }
    }

    /// The same kind of thing, and weapons only when they are as worn as
    /// each other, so that a fresh one never makes a worn one whole.
    pub(crate) fn stacks_with(&self, other: &Item) -> bool {
        self.is_kind_of(other) && (self.durability == other.durability || self.weapon().is_none())
    }

    /// Supplies are alike by type and goods by name. A story item is never
    /// like an ordinary one, so neither takes on the other's rules.
    pub(crate) fn is_kind_of(&self, other: &Item) -> bool {
        if self.story != other.story {
            return false;
        }
        match self.item_type {
            ItemType::Goods => other.item_type == ItemType::Goods && other.name == self.name,
            kind => other.item_type == kind,
        }
    }
}

/// What is wrong with a character sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SheetError {
    AgeOutOfRange(u32),
    NoTongue,
    DuplicateTongue(Tongue),
    /// A tongue being learned, with hundredths that are none or all of it.
    LearnedOutOfRange(Tongue, u32),
    /// A Scholar of a tongue they do not speak fluently.
    ScholarNotFluent(Tongue),
    /// A spirit's name listed for something that is no spirit.
    NotASpirit(MobId),
    DuplicateSpiritName(MobId),
    BlankBackground,
    /// A skill at a rank there is none of.
    RankOutOfRange(Skill, u32),
    BlankItem,
    EmptyStack(String),
    DuplicateItem(String),
    AttitudeOutOfRange(u32),
    FactionRepeated(FactionId),
    FollowerWithoutPlayerFaction,
    /// Two worn items name the same slot.
    DuplicateSlot(EquipSlot),
    /// A worn item does not fit the slot it sits in.
    ItemDoesNotFit {
        item: String,
        slot: EquipSlot,
    },
    /// A worn slot holds a stack rather than one item.
    EquippedCount(String),
}

impl fmt::Display for SheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SheetError::AgeOutOfRange(age) => {
                write!(f, "age {age} is outside {MIN_AGE} to {MAX_AGE}")
            }
            SheetError::NoTongue => write!(f, "no tongue is known"),
            SheetError::DuplicateTongue(tongue) => {
                write!(f, "the tongue {} is listed twice", tongue.name())
            }
            SheetError::LearnedOutOfRange(tongue, learned) => write!(
                f,
                "{learned} hundredths of {} is outside 1 to 99",
                tongue.name()
            ),
            SheetError::ScholarNotFluent(tongue) => {
                write!(f, "a Scholar of {} has to speak it fluently", tongue.name())
            }
            SheetError::NotASpirit(name) => write!(f, "\"{name}\" is not a spirit"),
            SheetError::DuplicateSpiritName(name) => {
                write!(f, "the spirit's name {} is listed twice", name.name())
            }
            SheetError::BlankBackground => write!(f, "the background is blank"),
            SheetError::RankOutOfRange(skill, rank) => write!(
                f,
                "rank {rank} of {} is outside 1 to {MAX_RANK}",
                skill.name()
            ),
            SheetError::BlankItem => write!(f, "an item has no name"),
            SheetError::EmptyStack(name) => write!(f, "none of \"{name}\" are carried"),
            SheetError::DuplicateItem(key) => write!(f, "\"{key}\" is carried twice"),
            SheetError::AttitudeOutOfRange(attitude) => {
                write!(
                    f,
                    "attitude {attitude} is outside {MIN_ATTITUDE} to {MAX_ATTITUDE}"
                )
            }
            SheetError::FactionRepeated(faction) => {
                write!(f, "the faction {} is listed twice", faction.key())
            }
            SheetError::FollowerWithoutPlayerFaction => {
                write!(f, "a follower does not carry the Player faction")
            }
            SheetError::DuplicateSlot(slot) => {
                write!(f, "two items are worn on the {slot}")
            }
            SheetError::ItemDoesNotFit { item, slot } => {
                write!(f, "\"{item}\" does not fit the {slot}")
            }
            SheetError::EquippedCount(name) => {
                write!(f, "\"{name}\" must be one item when it is worn")
            }
        }
    }
}
