//! The factions a character can belong to, and the hostility between them.
//!
//! A faction is named by its key, a [`FactionId`]. The list of factions is
//! data: the world holds it in [`crate::World::factions`].
//!
//! Hostility is directed. The Audsen Line's hostility toward the player is not
//! the player's hostility toward the Line. 100 is the least hostile and 0 is
//! the most hostile. A faction is always at 100 toward itself. The index runs
//! from [`MIN_HOSTILITY`] to [`MAX_HOSTILITY`].
//!
//! The live index is [`crate::World::hostility_toward`], and it changes with
//! the world.

use crate::combat::DefeatTable;
use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The most hostile end of the scale.
pub const MIN_HOSTILITY: u32 = 0;
/// The least hostile end of the scale. A faction is here toward itself.
pub const MAX_HOSTILITY: u32 = 100;

/// A faction, named by its key, such as `audsen`.
///
/// It is saved as its key. It also loads from the four names the factions
/// had when they were a fixed list (`Ecumenci`, `Bandit`, `Audsen`,
/// `Player`), and from `audsen`, the Line of Audsen's key before Lines had a
/// `line-` prefix, so older data and saves keep loading.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactionId(Cow<'static, str>);

impl FactionId {
    pub const ECUMENCI: FactionId = FactionId(Cow::Borrowed("ecumenci"));
    pub const BANDIT: FactionId = FactionId(Cow::Borrowed("bandit"));
    /// The Line of Audsen. Its key was `audsen` before factions formed a
    /// tree; that key still loads as this one.
    pub const AUDSEN: FactionId = FactionId(Cow::Borrowed("line-audsen"));
    /// The player's own faction. Followers are given it, and standing is
    /// measured toward it. It is never joinable: the player already belongs
    /// to it.
    pub const PLAYER: FactionId = FactionId(Cow::Borrowed("player"));

    pub fn new(key: impl Into<String>) -> FactionId {
        FactionId(Cow::Owned(key.into()))
    }

    pub fn key(&self) -> &str {
        &self.0
    }

    /// The key an old enum name stands for, if `name` is one of them.
    fn legacy(name: &str) -> Option<FactionId> {
        match name {
            "Ecumenci" => Some(FactionId::ECUMENCI),
            "Bandit" => Some(FactionId::BANDIT),
            "Audsen" | "audsen" => Some(FactionId::AUDSEN),
            "Player" => Some(FactionId::PLAYER),
            _ => None,
        }
    }
}

impl Serialize for FactionId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// What a faction is read from. ron hands a bare identifier such as `Audsen`
/// to an untagged enum as its name, and a quoted string as its text, so this
/// one form takes both. Neither `deserialize_any` nor
/// `deserialize_identifier` takes both in ron 0.12.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawFactionId {
    Key(String),
}

impl<'de> Deserialize<'de> for FactionId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<FactionId, D::Error> {
        let RawFactionId::Key(key) = RawFactionId::deserialize(deserializer)?;
        Ok(FactionId::legacy(&key).unwrap_or_else(|| FactionId::new(key)))
    }
}

/// One faction in the world's table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faction {
    pub id: FactionId,
    pub name: String,
    /// True when the player can potentially join this faction.
    pub joinable: bool,
    /// Free text the editor shows and keeps.
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub kind: FactionKind,
    /// The faction this one is a subfaction of: a county's province, a
    /// province's Pynumbra.
    #[serde(default)]
    pub parent: Option<FactionId>,
    /// The roles its members can hold, resolved from its role set and its
    /// own extras. Empty for a faction with none; it still has a head role,
    /// see [`Faction::head_role`].
    #[serde(default)]
    pub roles: Vec<FactionRole>,
    /// How much of this faction's grievance reaches its parent, in percent.
    #[serde(default = "default_parent_share")]
    pub parent_share: Share,
    /// How much of this faction's own grievance reaches each child, in
    /// percent.
    #[serde(default = "default_child_share")]
    pub child_share: Share,
    /// Whether the faction is in play at present. An inactive faction keeps
    /// its records, members and roles but records no new crimes. The live
    /// value is the world's; see [`crate::World::is_active`].
    #[serde(default = "yes")]
    pub active: bool,
    /// Whether its members may yield in a fight. `None` to go by its
    /// parent, and yes when no faction above says (Decided: surrender is
    /// set per faction).
    #[serde(default)]
    pub surrender: Option<bool>,
    /// What it does with those it beats in a fight (combat spec 7, C6).
    /// `None` to go by its parent, and [`DefeatTable::default`] when no
    /// faction above says. See [`crate::World::defeat_table`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defeat: Option<DefeatTable>,
}

fn default_parent_share() -> Share {
    DEFAULT_PARENT_SHARE
}

fn default_child_share() -> Share {
    DEFAULT_CHILD_SHARE
}

fn yes() -> bool {
    true
}

impl Faction {
    /// A faction with no parent, no roles, the default shares, active.
    pub fn new(id: FactionId, name: impl Into<String>, joinable: bool) -> Faction {
        Faction {
            id,
            name: name.into(),
            joinable,
            notes: String::new(),
            kind: FactionKind::Other,
            parent: None,
            roles: Vec::new(),
            parent_share: DEFAULT_PARENT_SHARE,
            child_share: DEFAULT_CHILD_SHARE,
            active: true,
            surrender: None,
            defeat: None,
        }
    }

    /// The role the head holds: the one marked `head`, or the implicit
    /// `head` role when none is.
    pub fn head_role(&self) -> RoleId {
        self.roles
            .iter()
            .find(|role| role.head)
            .map_or_else(|| RoleId::new(RoleId::HEAD), |role| role.key.clone())
    }

    /// The role a member with none assigned holds, if the faction has one.
    pub fn default_role(&self) -> Option<&RoleId> {
        self.roles
            .iter()
            .find(|role| role.default)
            .map(|role| &role.key)
    }

    /// The role with this key. The implicit head role is found too.
    pub fn role(&self, key: &RoleId) -> Option<FactionRole> {
        match self.roles.iter().find(|role| &role.key == key) {
            Some(role) => Some(role.clone()),
            None if key.key() == RoleId::HEAD && !self.roles.iter().any(|r| r.head) => {
                Some(FactionRole::implicit_head())
            }
            None => None,
        }
    }
}

/// The four factions the game had when they were a fixed list, in that
/// list's order, with their names and joinable flags. An old save without
/// a faction table gets these.
pub fn legacy_factions() -> Vec<Faction> {
    let faction = |id: FactionId, name: &str, joinable: bool| Faction::new(id, name, joinable);
    vec![
        faction(FactionId::ECUMENCI, "Ecumenci", true),
        faction(FactionId::BANDIT, "Bandit", true),
        faction(FactionId::AUDSEN, "Audsen Line", true),
        faction(FactionId::PLAYER, "Player", false),
    ]
}

/// The order an old save's hostility table was written in.
const LEGACY_ORDER: [FactionId; 4] = [
    FactionId::ECUMENCI,
    FactionId::BANDIT,
    FactionId::AUDSEN,
    FactionId::PLAYER,
];

/// The hostility used for an old save's table, and for pairs that today's
/// table leaves out.
const LEGACY_DEFAULT: u32 = 50;

/// The live hostility of every faction toward every faction.
///
/// It is directed: `from` toward `toward`. A pair that has no index of its
/// own reads as the default. A faction toward itself always reads
/// [`MAX_HOSTILITY`]. Saved with the world.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RawHostility")]
pub struct Hostility {
    default: u32,
    /// `from`, then `toward`, then the index. Never holds a faction toward
    /// itself, or an empty inner map.
    table: BTreeMap<FactionId, BTreeMap<FactionId, u32>>,
}

/// A saved hostility table, in either form. The old form is a 4 by 4 array
/// in [`LEGACY_ORDER`], with default 50.
#[derive(Deserialize)]
struct RawHostility {
    #[serde(default, deserialize_with = "present")]
    indexes: Option<[[u32; 4]; 4]>,
    #[serde(default = "legacy_default")]
    default: u32,
    #[serde(default)]
    table: BTreeMap<FactionId, BTreeMap<FactionId, u32>>,
}

/// Reads a field that is written bare, not as `Some(..)`, into an `Option`
/// that is `None` when the field is missing.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<[[u32; 4]; 4]>, D::Error> {
    <[[u32; 4]; 4]>::deserialize(deserializer).map(Some)
}

fn legacy_default() -> u32 {
    LEGACY_DEFAULT
}

impl From<RawHostility> for Hostility {
    fn from(raw: RawHostility) -> Hostility {
        let mut hostility = Hostility::new(raw.default);
        if let Some(indexes) = raw.indexes {
            for (i, from) in LEGACY_ORDER.iter().enumerate() {
                for (j, toward) in LEGACY_ORDER.iter().enumerate() {
                    hostility.set(from, toward, indexes[i][j]);
                }
            }
        }
        for (from, row) in &raw.table {
            for (toward, index) in row {
                hostility.set(from, toward, *index);
            }
        }
        hostility
    }
}

impl Hostility {
    /// A table with no pairs set, where every pair reads `default`.
    pub fn new(default: u32) -> Hostility {
        Hostility {
            default,
            table: BTreeMap::new(),
        }
    }

    /// The table the four old factions started from, exactly.
    pub fn legacy() -> Hostility {
        let (e, b, a, p) = (
            &FactionId::ECUMENCI,
            &FactionId::BANDIT,
            &FactionId::AUDSEN,
            &FactionId::PLAYER,
        );
        let mut hostility = Hostility::new(LEGACY_DEFAULT);
        for (from, toward, index) in [
            (e, p, 50),
            (e, b, 0),
            (e, a, 50),
            (a, p, 70),
            (a, b, 0),
            (a, e, 50),
            (b, p, 0),
            (b, e, 0),
            (b, a, 0),
            (p, e, 50),
            (p, b, 50),
            (p, a, 50),
        ] {
            hostility.set(from, toward, index);
        }
        hostility
    }

    pub fn get(&self, from: &FactionId, toward: &FactionId) -> u32 {
        if from == toward {
            return MAX_HOSTILITY;
        }
        self.table
            .get(from)
            .and_then(|row| row.get(toward))
            .copied()
            .unwrap_or(self.default)
    }

    /// Sets `from`'s index toward `toward`. A faction toward itself is
    /// always [`MAX_HOSTILITY`], so setting that does nothing.
    pub fn set(&mut self, from: &FactionId, toward: &FactionId, index: u32) {
        if from == toward {
            return;
        }
        self.table
            .entry(from.clone())
            .or_default()
            .insert(toward.clone(), index);
    }

    /// Returns the pair to the default.
    pub fn clear(&mut self, from: &FactionId, toward: &FactionId) {
        if let Some(row) = self.table.get_mut(from) {
            row.remove(toward);
            if row.is_empty() {
                self.table.remove(from);
            }
        }
    }

    /// True when the pair has an index of its own rather than the default.
    pub fn is_set(&self, from: &FactionId, toward: &FactionId) -> bool {
        self.table
            .get(from)
            .is_some_and(|row| row.contains_key(toward))
    }

    pub fn default_index(&self) -> u32 {
        self.default
    }

    pub fn set_default(&mut self, index: u32) {
        self.default = index;
    }

    /// Removes every index from or toward `id`.
    pub fn remove_faction(&mut self, id: &FactionId) {
        self.table.remove(id);
        self.table.retain(|_, row| {
            row.remove(id);
            !row.is_empty()
        });
    }

    /// Moves every index from or toward `old` to `new`.
    pub fn rename_faction(&mut self, old: &FactionId, new: &FactionId) {
        if old == new {
            return;
        }
        let mut pairs = Vec::new();
        for (from, row) in &self.table {
            for (toward, index) in row {
                if from == old || toward == old {
                    let from = if from == old { new } else { from };
                    let toward = if toward == old { new } else { toward };
                    pairs.push((from.clone(), toward.clone(), *index));
                }
            }
        }
        self.remove_faction(old);
        for (from, toward, index) in pairs {
            self.set(&from, &toward, index);
        }
    }
}

impl Default for Hostility {
    fn default() -> Hostility {
        Hostility::legacy()
    }
}

/// What a faction stands for in the political shape of the world. Only
/// [`FactionKind::Other`] is free of rules; the loader warns when a county's
/// parent is not a province, a province's not a Pynumbra, a Pynumbra's not
/// the Umbara, and a Line's not a Line.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum FactionKind {
    /// The Grymsol Elohaim's realm, the root of the political tree.
    Umbara,
    /// A noble Line of the Polipolyssia.
    Line,
    Pynumbra,
    Province,
    County,
    /// Anything else: the church, bandits, orders, the player.
    #[default]
    Other,
}

impl FactionKind {
    pub const ALL: [FactionKind; 6] = [
        FactionKind::Umbara,
        FactionKind::Line,
        FactionKind::Pynumbra,
        FactionKind::Province,
        FactionKind::County,
        FactionKind::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FactionKind::Umbara => "Umbara",
            FactionKind::Line => "Line",
            FactionKind::Pynumbra => "Pynumbra",
            FactionKind::Province => "Province",
            FactionKind::County => "County",
            FactionKind::Other => "Other",
        }
    }

    /// The kind a faction of this kind is expected to have as its parent.
    /// `None` when any parent, or none, is fine.
    pub fn expected_parent(self) -> Option<FactionKind> {
        match self {
            FactionKind::County => Some(FactionKind::Province),
            FactionKind::Province => Some(FactionKind::Pynumbra),
            FactionKind::Pynumbra => Some(FactionKind::Umbara),
            FactionKind::Line => Some(FactionKind::Line),
            FactionKind::Umbara | FactionKind::Other => None,
        }
    }
}

/// A role within a faction, named by its key, such as `prefect`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RoleId(pub String);

impl RoleId {
    /// The key of the head role a faction gets when its roles name none.
    pub const HEAD: &'static str = "head";
    /// The Ecumenci's office of Kraiark, which steadies a rite
    /// ([`crate::rites`]).
    pub const KRAIARK: &'static str = "kraiark";

    pub fn new(key: impl Into<String>) -> RoleId {
        RoleId(key.into())
    }

    pub fn key(&self) -> &str {
        &self.0
    }
}

/// The weight of a role nobody gives one: 100 %, a crime against them
/// counts at the crime's own severity.
pub const BASE_ROLE_WEIGHT: u32 = 100;

/// One role a faction's members can hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionRole {
    pub key: RoleId,
    pub name: String,
    /// At most one person holds it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unique: bool,
    /// How heavily a crime against a holder counts, in percent: 300 makes
    /// a murder of the holder weigh three times a murder of nobody special.
    #[serde(default = "base_role_weight")]
    pub weight: u32,
    /// The faction's head holds this role. A head role is always unique.
    #[serde(default, skip_serializing_if = "is_false")]
    pub head: bool,
    /// A member with no role assigned holds this one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub default: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl FactionRole {
    /// The head role a faction gets when its roles name none.
    pub fn implicit_head() -> FactionRole {
        FactionRole {
            key: RoleId::new(RoleId::HEAD),
            name: "Head".to_string(),
            unique: true,
            weight: BASE_ROLE_WEIGHT,
            head: true,
            default: false,
            notes: String::new(),
        }
    }
}

fn base_role_weight() -> u32 {
    BASE_ROLE_WEIGHT
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A share of grievance, in percent, from 0 to 100.
pub type Share = u32;

/// How much of a faction's grievance reaches its parent unless the data
/// says otherwise.
pub const DEFAULT_PARENT_SHARE: Share = 50;
/// How much of a faction's own grievance reaches each of its children
/// unless the data says otherwise.
pub const DEFAULT_CHILD_SHARE: Share = 25;

/// The kind of a crime, such as murder, with how much it weighs and how
/// fast the anger it causes fades.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrimeKind {
    pub key: String,
    pub name: String,
    /// The hostility a crime of this kind costs at a role weight of 100 %.
    pub severity: u32,
    /// Days for the hostility a crime causes to halve. The crime itself
    /// stays on the books until pardoned or paid. Never 0.
    pub half_life_days: u32,
}

/// The crime kinds a world gets when its data names none. ASSUMPTION:
/// placeholders from the design, for the author to tune.
pub fn default_crime_kinds() -> Vec<CrimeKind> {
    let kind = |key: &str, name: &str, severity, half_life_days| CrimeKind {
        key: key.to_string(),
        name: name.to_string(),
        severity,
        half_life_days,
    };
    vec![
        kind("murder", "Murder", 20, 60),
        kind("assault", "Assault", 8, 30),
        kind("theft", "Theft", 4, 14),
        kind("trespass", "Trespass", 2, 7),
        kind("lost", "Lost companion", 5, 60),
        kind("escape", "Escape from the law", 4, 14),
    ]
}
