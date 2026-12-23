//! Crimes, and the grievance they leave in the factions that record them.
//!
//! A crime is recorded by **each faction the victim belongs to** (primary
//! and secondary), weighted by the role the victim holds there, and by the
//! **county of the place** where it happened, unless that county is
//! already one of the victim's factions. A crime with no victim is recorded
//! by the county alone. Inactive factions record nothing.
//!
//! A record stays **open** until it is pardoned or paid. The hostility it
//! causes **fades** with its age: it halves every half-life of its kind.
//!
//! Grievance moves through the tree of factions (design, "Faction
//! hierarchy, roles and crimes", Casimir, 5 Dec 2026):
//!
//! ```text
//! own(F, X)  = Σ felt(r) over open records r of F charged to X
//! up(F, X)   = own(F, X) + Σ children C: up(C, X) × parent_share(C) / 100
//! down(F, X) = (own(P, X) + down(P, X)) × child_share(P) / 100, P = parent of F
//! effective  = clamp(table(F, X) − up(F, X) − down(F, X), 0, 100)
//! ```
//!
//! Only the wronged faction records a crime; its parents and children feel
//! it through these sums, so nothing is counted twice. A sibling's grievance
//! does not come back down.
//!
//! **Charged to:** the player's crimes are charged to the `player` faction.
//! Anyone else's, followers included, to their primary faction, unless that
//! is `player`, in which case to none: the record stands, but it moves no
//! hostility.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::calendar::HOURS_PER_DAY;
use crate::faction::{FactionId, FactionKind, RoleId, BASE_ROLE_WEIGHT, MAX_HOSTILITY};
use crate::ids::{PersonId, PlaceId};
use crate::world::World;

/// A crime's place in [`World::crimes`]. Stable: records are never removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CrimeId(pub u32);

/// Where a record stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrimeStatus {
    /// On the books. Its hostility fades, but it stays open.
    #[default]
    Open,
    Pardoned,
    Paid,
}

impl CrimeStatus {
    pub fn name(self) -> &'static str {
        match self {
            CrimeStatus::Open => "open",
            CrimeStatus::Pardoned => "pardoned",
            CrimeStatus::Paid => "paid",
        }
    }
}

/// One crime, as one faction recorded it. A crime recorded by three
/// factions is three records.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrimeRecord {
    pub id: CrimeId,
    /// The key of its [`crate::CrimeKind`].
    pub kind: String,
    pub offender: PersonId,
    pub victim: Option<PersonId>,
    /// The faction that records it.
    pub faction: FactionId,
    /// The role the victim held in that faction at the time, if any. `None`
    /// for an outsider, and for a crime with no victim.
    pub victim_role: Option<RoleId>,
    /// The faction the offender is charged to, frozen at the time. `None`
    /// when the offender answers to no faction (a follower of the player).
    pub charged_to: Option<FactionId>,
    pub place: Option<PlaceId>,
    /// [`World::absolute_hour`] when it was recorded.
    pub at: u64,
    /// The crime's severity times the victim's role weight, frozen.
    pub weight: u32,
    #[serde(default)]
    pub status: CrimeStatus,
    /// The law asks nothing for it, though only a pardon closes it: it has
    /// held the offender already ([`crate::law`]), or it was a sale, which
    /// is legal ([`crate::slaver`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub served: bool,
}

/// What the world needs to record a crime: see [`crate::Command::RecordCrime`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrimeReport {
    pub kind: String,
    pub offender: PersonId,
    pub victim: Option<PersonId>,
    /// Where it happened. `None` for where the offender is.
    pub place: Option<PlaceId>,
}

impl World {
    // ---- the tree -------------------------------------------------------

    /// The faction's parent, if it has one the world knows.
    pub fn parent_of(&self, faction: &FactionId) -> Option<&FactionId> {
        self.faction(faction)?.parent.as_ref()
    }

    /// The factions whose parent is this one, in table order.
    pub fn children_of<'a>(
        &'a self,
        faction: &'a FactionId,
    ) -> impl Iterator<Item = &'a FactionId> + 'a {
        self.factions
            .iter()
            .filter(move |f| f.parent.as_ref() == Some(faction))
            .map(|f| &f.id)
    }

    /// The faction's parent, its parent's parent, and so on, nearest first.
    /// Stops at a loop, which the loader refuses anyway.
    pub fn ancestors_of(&self, faction: &FactionId) -> Vec<FactionId> {
        let mut out: Vec<FactionId> = Vec::new();
        let mut at = faction.clone();
        while let Some(parent) = self.parent_of(&at) {
            if parent == faction || out.contains(parent) {
                break;
            }
            out.push(parent.clone());
            at = parent.clone();
        }
        out
    }

    /// The faction and every faction below it, the faction first.
    pub fn subtree_of(&self, faction: &FactionId) -> Vec<FactionId> {
        let mut out = vec![faction.clone()];
        let mut seen: BTreeSet<FactionId> = out.iter().cloned().collect();
        let mut i = 0;
        while i < out.len() {
            let children: Vec<FactionId> = self.children_of(&out[i]).cloned().collect();
            for child in children {
                if seen.insert(child.clone()) {
                    out.push(child);
                }
            }
            i += 1;
        }
        out
    }

    /// True when the person belongs to the faction or to any faction below
    /// it: a citizen of Klate is within Floyde and Maphlia.
    pub fn is_within(&self, person: PersonId, faction: &FactionId) -> bool {
        let Some(sheet) = self.person(person).and_then(|p| p.sheet.as_ref()) else {
            return false;
        };
        std::iter::once(&sheet.primary)
            .chain(sheet.secondary.iter())
            .any(|own| own == faction || self.ancestors_of(own).contains(faction))
    }

    /// Whether the faction is in play now. False for one the world doesn't
    /// know.
    pub fn is_active(&self, faction: &FactionId) -> bool {
        self.faction(faction).is_some_and(|f| f.active)
    }

    // ---- roles ----------------------------------------------------------

    /// Who holds the role in the faction now, head role included.
    pub fn holders(&self, faction: &FactionId, role: &RoleId) -> Vec<PersonId> {
        let Some(f) = self.faction(faction) else {
            return Vec::new();
        };
        if &f.head_role() == role {
            return self.head_of(faction).into_iter().collect();
        }
        self.role_holders
            .get(faction)
            .and_then(|roles| roles.get(role))
            .cloned()
            .unwrap_or_default()
    }

    /// The roles the person holds in the faction, head role included. A
    /// member who holds none holds the faction's default role, if it has one.
    /// Empty for someone who is not a member.
    pub fn roles_of(&self, person: PersonId, faction: &FactionId) -> Vec<RoleId> {
        let Some(f) = self.faction(faction) else {
            return Vec::new();
        };
        let member = self
            .person(person)
            .and_then(|p| p.sheet.as_ref())
            .is_some_and(|sheet| sheet.belongs_to(faction));
        if !member {
            return Vec::new();
        }
        let mut held = Vec::new();
        if self.head_of(faction) == Some(person) {
            held.push(f.head_role());
        }
        if let Some(roles) = self.role_holders.get(faction) {
            for (role, people) in roles {
                if people.contains(&person) {
                    held.push(role.clone());
                }
            }
        }
        if held.is_empty() {
            if let Some(default) = f.default_role() {
                held.push(default.clone());
            }
        }
        held
    }

    /// True when the person holds the role in the faction, counting the
    /// default role for a member with none.
    pub fn has_role(&self, person: PersonId, faction: &FactionId, role: &RoleId) -> bool {
        self.roles_of(person, faction).contains(role)
    }

    // ---- crimes ---------------------------------------------------------

    /// The faction a crime by `offender` is charged to. See the module notes.
    pub fn charged_to(&self, offender: PersonId) -> Option<FactionId> {
        let person = self.person(offender)?;
        if person.is_player() {
            return Some(FactionId::PLAYER);
        }
        let primary = &person.sheet.as_ref()?.primary;
        (primary != &FactionId::PLAYER).then(|| primary.clone())
    }

    /// The hostility a record causes now, after fading. 0 once it is no
    /// longer open.
    pub fn felt(&self, record: &CrimeRecord) -> u32 {
        if record.status != CrimeStatus::Open {
            return 0;
        }
        let half_life_hours = self
            .crime_kinds
            .iter()
            .find(|k| k.key == record.kind)
            .map_or(1, |k| {
                u64::from(k.half_life_days.max(1)) * u64::from(HOURS_PER_DAY)
            });
        let age = self.absolute_hour().saturating_sub(record.at);
        faded(record.weight, age, half_life_hours)
    }

    /// The faded weight of the open records `faction` itself holds against
    /// offenders charged to `toward`.
    pub fn own_grievance(&self, faction: &FactionId, toward: &FactionId) -> u32 {
        self.crimes
            .iter()
            .filter(|r| &r.faction == faction && r.charged_to.as_ref() == Some(toward))
            .map(|r| self.felt(r))
            .fold(0u32, u32::saturating_add)
    }

    /// The faction's own grievance plus what climbs to it from below.
    pub fn grievance_up(&self, faction: &FactionId, toward: &FactionId) -> u32 {
        self.grievance_up_inner(faction, toward, &mut BTreeSet::new())
    }

    fn grievance_up_inner(
        &self,
        faction: &FactionId,
        toward: &FactionId,
        seen: &mut BTreeSet<FactionId>,
    ) -> u32 {
        if !seen.insert(faction.clone()) {
            return 0;
        }
        let mut sum = self.own_grievance(faction, toward);
        let children: Vec<FactionId> = self.children_of(faction).cloned().collect();
        for child in children {
            let share = self.faction(&child).map_or(0, |c| c.parent_share);
            let up = self.grievance_up_inner(&child, toward, seen);
            sum = sum.saturating_add(scale(up, share));
        }
        sum
    }

    /// What reaches the faction from its ancestors' own grievance.
    pub fn grievance_down(&self, faction: &FactionId, toward: &FactionId) -> u32 {
        // Walk from the root down to the faction, carrying the share.
        let mut chain = self.ancestors_of(faction);
        chain.reverse();
        let mut carried = 0u32;
        for ancestor in &chain {
            let own = self.own_grievance(ancestor, toward);
            let share = self.faction(ancestor).map_or(0, |a| a.child_share);
            carried = scale(own.saturating_add(carried), share);
        }
        carried
    }

    /// How hostile `from` is toward `toward` before any crime: the table.
    pub fn base_hostility_toward(&self, from: &FactionId, toward: &FactionId) -> u32 {
        self.hostility.get(from, toward)
    }

    /// The open records by `offender`'s crimes that `faction` or any
    /// faction below it holds.
    pub fn open_crimes_within(&self, faction: &FactionId, offender: PersonId) -> u32 {
        let tree: BTreeSet<FactionId> = self.subtree_of(faction).into_iter().collect();
        self.crimes
            .iter()
            .filter(|r| {
                r.status == CrimeStatus::Open && r.offender == offender && tree.contains(&r.faction)
            })
            .count() as u32
    }

    /// The factions that would record a crime against `victim` at `place`,
    /// each with the victim's role there and the role's weight. Inactive
    /// factions are left out.
    pub fn recording_factions(
        &self,
        victim: Option<PersonId>,
        place: Option<PlaceId>,
    ) -> Vec<(FactionId, Option<RoleId>, u32)> {
        let mut out: Vec<(FactionId, Option<RoleId>, u32)> = Vec::new();
        if let Some(sheet) = victim
            .and_then(|v| self.person(v))
            .and_then(|p| p.sheet.as_ref())
        {
            for faction in std::iter::once(&sheet.primary).chain(sheet.secondary.iter()) {
                if !self.is_active(faction) || out.iter().any(|(f, ..)| f == faction) {
                    continue;
                }
                let Some(def) = self.faction(faction) else {
                    continue;
                };
                let roles = self.roles_of(victim.unwrap_or(PersonId(0)), faction);
                // The heaviest role they hold there is the one that counts.
                let best = roles
                    .iter()
                    .filter_map(|r| def.role(r).map(|role| (r.clone(), role.weight)))
                    .max_by_key(|(_, weight)| *weight);
                match best {
                    Some((role, weight)) => out.push((faction.clone(), Some(role), weight)),
                    None => out.push((faction.clone(), None, BASE_ROLE_WEIGHT)),
                }
            }
        }
        let county = place
            .and_then(|p| self.place(p))
            .and_then(|p| p.county.clone())
            .filter(|c| self.is_active(c))
            .filter(|c| {
                self.faction(c)
                    .is_some_and(|f| f.kind == FactionKind::County)
            });
        if let Some(county) = county {
            if !out.iter().any(|(f, ..)| f == &county) {
                out.push((county, None, BASE_ROLE_WEIGHT));
            }
        }
        out
    }
}

/// `value × percent / 100`, rounded down, without overflow.
fn scale(value: u32, percent: u32) -> u32 {
    (u64::from(value) * u64::from(percent) / 100) as u32
}

/// Effective hostility from a table value and the two grievances.
pub(crate) fn effective(table: u32, up: u32, down: u32) -> u32 {
    table
        .saturating_sub(up)
        .saturating_sub(down)
        .min(MAX_HOSTILITY)
}

/// `2^(-1/2^(k+1))` in 32-bit fixed point (`× 2^32`, rounded down), for
/// `k` = 0 to 15: the halving factor of one binary digit of a fractional
/// half-life.
const INV_ROOTS_OF_TWO: [u64; 16] = [
    0xB504_F333,
    0xD744_FCCA,
    0xEAC0_C6E7,
    0xF525_7D15,
    0xFA83_B2DB,
    0xFD3E_0C0C,
    0xFE9E_115C,
    0xFF4E_CB59,
    0xFFA7_5652,
    0xFFD3_A751,
    0xFFE9_D2B2,
    0xFFF4_E91B,
    0xFFFA_747E,
    0xFFFD_3A3B,
    0xFFFE_9D1C,
    0xFFFF_4E8E,
];

/// `weight × 2^(-age / half_life)`, rounded down, in integers only, so it
/// gives the same answer on every machine and on the web build.
///
/// Whole half-lives are shifts. The part of a half-life left over is read
/// one binary digit at a time (16 digits), multiplying by `2^(-1/2^k)` in
/// 32-bit fixed point for each digit that is set.
fn faded(weight: u32, age: u64, half_life: u64) -> u32 {
    let half_life = half_life.max(1);
    let whole = age / half_life;
    if whole >= 32 {
        return 0;
    }
    let mut rest = age % half_life;
    let mut factor: u64 = 1 << 32;
    for root in INV_ROOTS_OF_TWO {
        rest *= 2;
        if rest >= half_life {
            rest -= half_life;
            factor = (factor * root) >> 32;
        }
    }
    ((u64::from(weight) * factor) >> 32 >> whole) as u32
}

#[cfg(test)]
mod tests {
    use super::faded;

    /// Whole half-lives halve, and half a half-life is one over root two:
    /// (weight, age, half-life, faded weight).
    #[test]
    fn faded_weights_are_pinned() {
        for (weight, age, half, expected) in [
            (100, 0, 24, 100),
            (100, 24, 24, 50),
            (100, 48, 24, 25),
            (100, 24 * 40, 24, 0),
            // 100 / √2 = 70.71
            (100, 12, 24, 70),
            // 1000 × 2^(-1/4) = 840.9
            (1000, 6, 24, 840),
        ] {
            assert_eq!(faded(weight, age, half), expected, "{weight} {age} {half}");
        }
    }

    #[test]
    #[allow(clippy::disallowed_methods)]
    fn matches_the_float_curve_within_one() {
        for half in [24u64, 72, 168, 720] {
            for age in (0..half * 6).step_by(5) {
                for weight in [1u32, 7, 25, 100, 999] {
                    let float = (f64::from(weight) * 0.5f64.powf(age as f64 / half as f64)).floor();
                    let int = f64::from(faded(weight, age, half));
                    assert!((float - int).abs() <= 1.0, "{weight} {age} {half}");
                }
            }
        }
    }
}
