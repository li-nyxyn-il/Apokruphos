//! The names and keys people already have (NPC Generation Pipeline design,
//! Phase E, step 14), so that a second batch never repeats a first one's.
//!
//! The people files are the registry: there is no second list to keep in
//! step, and deleting someone frees their name.

use std::collections::BTreeSet;
use std::path::Path;
use varif_core::{PersonFile, World};

/// Names and keys in use outside the batch being made. Generated people
/// never take one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    names: BTreeSet<String>,
    keys: BTreeSet<String>,
}

impl Registry {
    /// Everyone with a file in `people_dir`. A folder that is not there
    /// holds nobody. A file that does not read is an error: the name in it
    /// could otherwise be given out again.
    pub fn read(people_dir: &Path) -> Result<Registry, String> {
        let mut registry = Registry::default();
        let files = varif_core::read_people_dir(people_dir)
            .map_err(|e| format!("{}: {e}", people_dir.display()))?;
        for (stem, text) in files {
            let person: PersonFile = ron::from_str(&text)
                .map_err(|e| format!("{}/{stem}.ron: {e}", people_dir.display()))?;
            registry.add(&stem, &person.name);
            registry.add(&person.key, &person.name);
        }
        Ok(registry)
    }

    /// Adds one person.
    pub fn add(&mut self, key: &str, name: &str) {
        self.keys.insert(key.to_string());
        self.names.insert(name.to_string());
    }

    /// Adds everyone in the world, the main file's cast included.
    pub fn add_world(&mut self, world: &World) {
        for person in &world.people {
            self.add(&person.key, &person.name);
        }
    }

    /// Adds everyone in another registry.
    pub fn merge(&mut self, other: Registry) {
        self.names.extend(other.names);
        self.keys.extend(other.keys);
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    pub fn has_name(&self, name: &str) -> bool {
        self.names.contains(name)
    }
}
