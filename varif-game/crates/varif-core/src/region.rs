//! Regions of the world, as data.
//!
//! The world file lists its regions (`data/world/regions.ron`) and each place
//! names one by key. The four Pynumbra are the starting set, not a fixed list:
//! a new region is a new entry in the data, with no change to the code.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;

/// A region, named by its key, such as `shentzlia`.
///
/// It is saved as its key. It also loads from the four names the regions had
/// when they were a fixed list (`Aphlora`, `Maphlia`, `Shentzlia`,
/// `Ptormia`), so older data and saves keep loading.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionId(Cow<'static, str>);

impl RegionId {
    pub const APHLORA: RegionId = RegionId(Cow::Borrowed("aphlora"));
    pub const MAPHLIA: RegionId = RegionId(Cow::Borrowed("maphlia"));
    pub const SHENTZLIA: RegionId = RegionId(Cow::Borrowed("shentzlia"));
    pub const PTORMIA: RegionId = RegionId(Cow::Borrowed("ptormia"));

    pub fn new(key: impl Into<String>) -> RegionId {
        RegionId(Cow::Owned(key.into()))
    }

    pub fn key(&self) -> &str {
        &self.0
    }

    /// The key an old enum name stands for, if `name` is one of them.
    fn legacy(name: &str) -> Option<RegionId> {
        match name {
            "Aphlora" => Some(RegionId::APHLORA),
            "Maphlia" => Some(RegionId::MAPHLIA),
            "Shentzlia" => Some(RegionId::SHENTZLIA),
            "Ptormia" => Some(RegionId::PTORMIA),
            _ => None,
        }
    }
}

impl Serialize for RegionId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// What a region is read from: a quoted key, or a bare old name such as
/// `Shentzlia`. See `RawFactionId` for why one untagged form takes both.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawRegionId {
    Key(String),
}

impl<'de> Deserialize<'de> for RegionId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<RegionId, D::Error> {
        let RawRegionId::Key(key) = RawRegionId::deserialize(deserializer)?;
        Ok(RegionId::legacy(&key).unwrap_or_else(|| RegionId::new(key)))
    }
}

/// One region of the world.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    pub key: RegionId,
    pub name: String,
    /// Free text the editor shows and keeps. Written only when there is any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// The region's latitude for the sun, in thousandths of a degree north
    /// (Pixel Vista spec §4.1). `None` takes
    /// [`crate::sun::DEFAULT_LATITUDE_MDEG`]; written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latitude_mdeg: Option<i32>,
}

impl Region {
    /// The latitude the sun is worked out at in this region.
    pub fn latitude(&self) -> i32 {
        self.latitude_mdeg
            .unwrap_or(crate::sun::DEFAULT_LATITUDE_MDEG)
    }
}

/// The four Pynumbra, as they were when regions were a fixed list. A world
/// file or a save with no list of regions gets these.
pub fn legacy_regions() -> Vec<Region> {
    let region = |key: RegionId, name: &str| Region {
        key,
        name: name.to_string(),
        notes: String::new(),
        latitude_mdeg: None,
    };
    vec![
        region(RegionId::APHLORA, "Aphlora"),
        region(RegionId::MAPHLIA, "Maphlia"),
        region(RegionId::SHENTZLIA, "Shentzlia"),
        region(RegionId::PTORMIA, "Ptormia"),
    ]
}
