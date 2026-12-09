//! Who is who in a fight, as one number.

use serde::{Deserialize, Serialize};
use std::fmt;

/// What kind of thing an [`ActorKey`] names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ActorKind {
    /// A person with a sheet. The id is a hash of [`crate::Person::key`].
    Person = 0,
    /// A stored mob, by its uid.
    Mob = 1,
    /// An encounter mob with no stored uid, by a fixed slot number that is
    /// the same on the macro card and in the scene.
    Slot = 2,
}

/// A fighter's key: its kind and id packed into one `u64`.
///
/// `PersonId` and a mob uid can hold the same number, so neither is used
/// alone. The key orders fighters, keys their random draws and orders their
/// events. A person's part is the FNV-1a hash of their [`crate::Person::key`]
/// over its bytes, never the table index (which can change) and never
/// `std`'s `Hash`, whose output is not fixed across builds.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ActorKey(pub u64);

const ID_BITS: u32 = 56;
const ID_MASK: u64 = (1 << ID_BITS) - 1;

impl ActorKey {
    pub fn new(kind: ActorKind, id: u64) -> ActorKey {
        ActorKey(((kind as u64) << ID_BITS) | (id & ID_MASK))
    }

    /// The key of a person, from their stable text key.
    pub fn person(key: &str) -> ActorKey {
        ActorKey::new(ActorKind::Person, fnv1a64(key.as_bytes()))
    }

    pub fn mob(uid: u32) -> ActorKey {
        ActorKey::new(ActorKind::Mob, u64::from(uid))
    }

    pub fn slot(slot: u32) -> ActorKey {
        ActorKey::new(ActorKind::Slot, u64::from(slot))
    }

    pub fn kind(self) -> ActorKind {
        match self.0 >> ID_BITS {
            0 => ActorKind::Person,
            1 => ActorKind::Mob,
            _ => ActorKind::Slot,
        }
    }

    pub fn id(self) -> u64 {
        self.0 & ID_MASK
    }
}

impl fmt::Debug for ActorKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}#{:x}", self.kind(), self.id())
    }
}

/// 64-bit FNV-1a over bytes. Fixed forever: fight logs depend on it.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_matches_the_published_vectors() {
        assert_eq!(fnv1a64(b""), 0xCBF2_9CE4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xAF63_DC4C_8601_EC8C);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_F739_67E8);
    }

    #[test]
    fn kinds_never_collide() {
        assert_ne!(ActorKey::mob(7), ActorKey::slot(7));
        assert_eq!(ActorKey::mob(7).kind(), ActorKind::Mob);
        assert_eq!(ActorKey::mob(7).id(), 7);
        assert_eq!(ActorKey::person("hest").kind(), ActorKind::Person);
        assert_eq!(ActorKey::person("hest"), ActorKey::person("hest"));
    }
}
