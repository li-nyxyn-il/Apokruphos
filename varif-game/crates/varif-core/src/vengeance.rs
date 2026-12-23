//! Those whose kin or lord the player murdered (Death and Capture design,
//! "Who does what when they beat you"; approved, Casimir, 22 Dec 2026).
//!
//! In an ordinary game nobody else who beats the player may kill them. These
//! usually take the player captive, but may kill them, and the player is told
//! so before the first blow ([`THEY_MEAN_TO_KILL`]). The player can still
//! flee, yield, which always saves the one who yields, or pay the blood price
//! ([`crate::Command::PayBloodPrice`]) before anyone has struck.
//!
//! A murder is held by the victim's kin, who are the members of their Line,
//! and by those the victim was lord to, who are the members of a faction they
//! were the head of. It is held until the crime is paid or pardoned, whatever
//! a court has done about it. Guards answer for the law and not for
//! themselves, and robbers avenge nobody.

use crate::captivity::CaptorKind;
use crate::combat::Side;
use crate::command::{CommandError, Event};
use crate::crime::{CrimeId, CrimeRecord, CrimeStatus};
use crate::faction::{FactionId, FactionKind};
use crate::ids::PersonId;
use crate::text::coins_text;
use crate::world::World;

/// What the fight screen says before the first blow. The design's words.
pub const THEY_MEAN_TO_KILL: &str = "They mean to kill you.";

impl World {
    /// The open murders by the player that `person` would kill them for.
    pub fn murders_held_by(&self, person: PersonId) -> Vec<CrimeId> {
        if self.captor_kind(Some(person)) != CaptorKind::Family {
            return Vec::new();
        }
        let sheet = self.person(person).and_then(|p| p.sheet.as_ref());
        let (Some(sheet), Some(player)) = (sheet, self.player_id()) else {
            return Vec::new();
        };
        let of_theirs = |record: &&CrimeRecord| {
            let kin = |faction: &FactionId| {
                let faction = self.faction(faction);
                faction.is_some_and(|f| f.kind == FactionKind::Line)
            };
            record.offender == player
                && record.kind == "murder"
                && record.status == CrimeStatus::Open
                && record.victim != Some(person)
                && sheet.belongs_to(&record.faction)
                && (kin(&record.faction) || self.was_head(record))
        };
        let held = self.crimes.iter().filter(of_theirs);
        held.map(|record| record.id).collect()
    }

    /// The foe in the fight who would kill the player for a murder.
    fn avenger(&self) -> Option<PersonId> {
        let active = self.fight.as_ref()?;
        let foes = active.people.iter().filter(|(key, _)| {
            let fighter = active.fight.fighter(**key);
            fighter.is_some_and(|f| f.side != Side::PARTY)
        });
        let mut foes = foes.map(|(_, id)| *id);
        foes.find(|id| !self.murders_held_by(*id).is_empty())
    }

    /// True from when a fight with someone who would kill the player begins
    /// until its first round is played.
    pub fn they_mean_to_kill(&self) -> bool {
        let first = self.fight.as_ref().is_some_and(|a| a.fight.round == 1);
        first && self.avenger().is_some()
    }

    /// What would end the fight before the first blow, in copper. `None` when
    /// they want no price: the player attacked them, or the murdered was the
    /// head of a faction, which takes a pardon.
    pub fn kin_price(&self) -> Option<u32> {
        let active = self.fight.as_ref()?;
        if !self.they_mean_to_kill() || active.cause.opened_by() == Side::PARTY {
            return None;
        }
        self.price_of(&self.murders_held_by(self.avenger()?))
    }

    /// The warning, with the price when they would take one.
    pub fn kill_warning(&self) -> Option<String> {
        self.they_mean_to_kill().then(|| match self.kin_price() {
            // PLACEHOLDER words.
            Some(copper) => format!(
                "{THEY_MEAN_TO_KILL} The blood price is {}.",
                coins_text(copper)
            ),
            None => THEY_MEAN_TO_KILL.to_string(),
        })
    }

    /// See [`crate::Command::PayBloodPrice`].
    pub(crate) fn pay_blood_price(&mut self) -> Result<Vec<Event>, CommandError> {
        if self.fight.is_none() {
            return Err(CommandError::NoFight);
        }
        let copper = self.kin_price().ok_or(CommandError::NoBloodPrice)?;
        let avenger = self.avenger().ok_or(CommandError::NoBloodPrice)?;
        let held = self.murders_held_by(avenger);
        let (paid, spent) = self.party_pays(copper);
        if !paid {
            return Err(CommandError::CannotAfford);
        }
        let mut events = vec![Event::BloodPricePaid { copper }];
        events.extend(spent);
        events.extend(self.close_crimes(&self.every_record_of(&held)));
        // Nobody has struck, so there is nothing to write back.
        if let Some(active) = self.fight.take() {
            self.time_mode = active.resume_mode;
        }
        Ok(events)
    }

    /// Every open record of the same murders, whoever wrote it down: paid to
    /// one, a murder is paid for.
    fn every_record_of(&self, murders: &[CrimeId]) -> Vec<CrimeId> {
        let record = |id: &CrimeId| self.crimes.get(id.0 as usize);
        let same = |other: &CrimeRecord| {
            murders.iter().filter_map(record).any(|murder| {
                (murder.offender, murder.victim, murder.at)
                    == (other.offender, other.victim, other.at)
                    && murder.kind == other.kind
            })
        };
        let all = self.crimes.iter();
        all.filter(|other| other.status == CrimeStatus::Open && same(other))
            .map(|other| other.id)
            .collect()
    }

    /// The blood price of these murders, each counted once at its heaviest.
    /// `None` when one of them takes a pardon.
    fn price_of(&self, murders: &[CrimeId]) -> Option<u32> {
        let mut deeds: Vec<(Option<PersonId>, u64, u32)> = Vec::new();
        for id in self.every_record_of(murders) {
            let record = self.crimes.get(id.0 as usize)?;
            if self.was_head(record) {
                return None;
            }
            let price = self.price_of_record(record)?;
            let deed = (record.victim, record.at);
            match deeds.iter_mut().find(|(v, at, _)| (*v, *at) == deed) {
                Some((.., most)) => *most = price.max(*most),
                None => deeds.push((deed.0, deed.1, price)),
            }
        }
        let sum = deeds.iter().map(|(.., price)| *price);
        Some(sum.fold(0, u32::saturating_add))
    }
}
