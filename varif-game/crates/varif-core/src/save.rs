//! Saving and loading a game with the party on the ground (Pixel Vista
//! roadmap step 70).
//!
//! A save is the whole [`World`] (the macro state, with the game seed), and,
//! when the party has dropped in, the bubble's own state: the minute it was
//! made at, its middle chunk, the party's cell, where on the road the party
//! is, and where the people and the creatures in it stand. The bubble's chunks are not saved:
//! they are generated again from the seed and the ground, which gives the
//! same bytes every time.
//!
//! Terrain edits (step 67) are world data, never part of a save (spec
//! §10.4). A save records only their fingerprint ([`TerrainEdits::digest`]),
//! so a load can say when the ground has been edited since.
//!
//! A save written before this format (a bare world, as `varif-cli save`
//! writes) still loads, with no bubble.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::bubble::{Bubble, RoadSpot, WorldGen};
use crate::edits::TerrainEdits;
use crate::ids::PersonId;
use crate::roam::MobInstance;
use crate::space::{ChunkCoord, WorldCell};
use crate::world::World;

/// The version of the save format this build writes.
pub const SAVE_FORMAT: u32 = 1;

/// Places whose spelling changed after saves were written: the old key, the
/// new key and the new name (Casimir's spellings, 6 Dec 2026). A save with an
/// old key is brought up to date as it loads, so the map, the roads and the
/// sun still find the place.
pub const RENAMED_PLACES: &[(&str, &str, &str)] = &[
    ("danon", "dannon", "Dannon"),
    ("corvus", "korvus", "Korvus"),
];

/// People whose spelling changed after saves were written: the old key and
/// name, then the new ones (Casimir's spelling, 21 Dec 2026).
pub const RENAMED_PEOPLE: &[(&str, &str, &str, &str)] =
    &[("jonnoj", "Kraiark Jonnoj", "jhonnohj", "Kraiark Jhonnohj")];

/// A save's text with today's spelling of everyone. A person's key is written
/// in many parts of a save besides their own entry (offices, quests, talks
/// told), so the text is mended before it is read.
pub(crate) fn respell_people(text: &str) -> Cow<'_, str> {
    let mut text = Cow::Borrowed(text);
    for (old_key, old_name, key, name) in RENAMED_PEOPLE {
        let quoted = format!("\"{old_key}\"");
        for (old, new) in [(&*quoted, &*format!("\"{key}\"")), (old_name, name)] {
            if text.contains(old) {
                text = Cow::Owned(text.replace(old, new));
            }
        }
    }
    text
}

/// Gives the places of `world` their current spellings.
fn respell_places(world: &mut World) {
    for place in &mut world.places {
        if let Some(&(_, key, name)) = RENAMED_PLACES.iter().find(|(old, _, _)| place.key == *old) {
            place.key = key.to_string();
            place.name = name.to_string();
        }
    }
}

/// A saved game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameSave {
    pub format: u32,
    pub world: World,
    /// The bubble, when the party had dropped in.
    #[serde(default)]
    pub ground: Option<GroundSave>,
    /// The fingerprint of the terrain edits the ground stood on.
    #[serde(default)]
    pub edits: Option<String>,
}

/// The bubble's own state, without its chunks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundSave {
    pub minute: u64,
    pub centre: ChunkCoord,
    pub party: WorldCell,
    pub road: Option<RoadSpot>,
    pub people: Vec<(PersonId, WorldCell)>,
    /// The creatures roaming in it. A save from before they existed has none.
    #[serde(default)]
    pub mobs: Vec<MobInstance>,
    /// The creatures' clock ([`Bubble::mob_quarters`]).
    #[serde(default)]
    pub mob_quarters: u64,
}

impl GameSave {
    /// A save of `world`, with `bubble` when the party has dropped in, on
    /// ground with `edits`.
    pub fn new(world: &World, bubble: Option<&Bubble>, edits: &TerrainEdits) -> GameSave {
        GameSave {
            format: SAVE_FORMAT,
            world: world.clone(),
            ground: bubble.map(|b| GroundSave {
                minute: b.minute,
                centre: b.centre,
                party: b.party,
                road: b.road.clone(),
                people: b.people.clone(),
                mobs: b.mobs.clone(),
                mob_quarters: b.mob_quarters,
            }),
            edits: Some(edits.digest()),
        }
    }

    /// The save as text.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }

    /// Reads a save, or a bare world from before this format.
    pub fn from_ron(text: &str) -> Result<GameSave, String> {
        let text = &*respell_people(text);
        match ron::from_str::<GameSave>(text) {
            Ok(mut save) => {
                if save.format != SAVE_FORMAT {
                    return Err(format!(
                        "save format {} is not one this build reads ({SAVE_FORMAT})",
                        save.format
                    ));
                }
                save.world.settle_after_reading();
                respell_places(&mut save.world);
                Ok(save)
            }
            Err(error) => World::from_ron(text)
                .map(|mut world| {
                    respell_places(&mut world);
                    world
                })
                .map(|world| GameSave {
                    format: SAVE_FORMAT,
                    world,
                    ground: None,
                    edits: None,
                })
                .map_err(|_| error.to_string()),
        }
    }

    /// The world and the bubble, on `gen`, with a note when the ground has
    /// been edited since the save. Refused when `gen` is another seed's
    /// ground.
    pub fn restore(
        &self,
        gen: &WorldGen,
    ) -> Result<(World, Option<Bubble>, Option<String>), String> {
        let world = self.world.clone();
        if gen.seed != world.game_seed() {
            return Err(format!(
                "the ground is for seed {}, the save for seed {}",
                gen.seed,
                world.game_seed()
            ));
        }
        let note = match &self.edits {
            Some(saved) if *saved != gen.maps.edits.digest() && self.ground.is_some() => Some(
                "The ground has been edited since this save; the party stands on today's ground."
                    .to_string(),
            ),
            _ => None,
        };
        let bubble = self.ground.as_ref().map(|g| Bubble::restore(gen, g));
        Ok((world, bubble, note))
    }
}
