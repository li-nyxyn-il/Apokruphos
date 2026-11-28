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
/// `Player`), so older data and saves keep loading.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactionId(Cow<'static, str>);

impl FactionId {
    pub const ECUMENCI: FactionId = FactionId(Cow::Borrowed("ecumenci"));
    pub const BANDIT: FactionId = FactionId(Cow::Borrowed("bandit"));
    /// The Audsen Line.
    pub const AUDSEN: FactionId = FactionId(Cow::Borrowed("audsen"));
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
            "Audsen" => Some(FactionId::AUDSEN),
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
}

/// The four factions the game had when they were a fixed list, in that
/// list's order, with their names and joinable flags. An old save without
/// a faction table gets these.
pub fn legacy_factions() -> Vec<Faction> {
    let faction = |id: FactionId, name: &str, joinable: bool| Faction {
        id,
        name: name.to_string(),
        joinable,
        notes: String::new(),
    };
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
