//! Attacks and killings outside a fight, and the crimes they make.

use super::*;

impl World {
    /// The living NPC with this id.
    pub(super) fn living_npc(&self, id: PersonId) -> Result<&crate::world::Person, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        if person.dead {
            return Err(CommandError::Dead(id));
        }
        Ok(person)
    }

    /// Records a crime of `kind` by `by` against `victim`, when `by` is the
    /// player and the world knows the kind. Placeholder combat only.
    pub(crate) fn combat_crime(
        &mut self,
        kind: &str,
        victim: PersonId,
        by: Option<PersonId>,
    ) -> Vec<Event> {
        let player = self.player_id();
        if by.is_none() || by != player || !self.crime_kinds.iter().any(|k| k.key == kind) {
            return Vec::new();
        }
        self.record_crime(CrimeReport {
            kind: kind.to_string(),
            offender: by.expect("checked"),
            victim: Some(victim),
            place: Some(self.party_at),
        })
        .unwrap_or_default()
    }

    /// See [`Command::Kill`].
    pub(super) fn kill(
        &mut self,
        id: PersonId,
        by: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        self.living_npc(id)?;
        if let Some(by) = by {
            self.person(by).ok_or(CommandError::UnknownPerson(by))?;
        }
        let person = &mut self.people[id.index()];
        person.dead = true;
        person.in_party = false;
        person.recruitable = false;
        let mut events = vec![Event::Killed { person: id, by }];
        events.extend(self.combat_crime("murder", id, by));
        self.keep_animals_of(id);
        events.extend(self.settle_animals());
        Ok(events)
    }

    /// See [`Command::BeginFight`].
    pub(super) fn player_attacks(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        self.living_npc(id)?;
        if self.people[id.index()].in_party {
            return Err(CommandError::AlreadyInParty);
        }
        if !self.nearby_npcs().contains(&id) {
            return Err(CommandError::NotHere);
        }
        self.begin_fight(FightCause::PlayerAttack { person: id }, &[id])
    }

    /// See [`Command::Attack`].
    pub(super) fn attack(
        &mut self,
        id: PersonId,
        by: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        self.living_npc(id)?;
        if let Some(by) = by {
            self.person(by).ok_or(CommandError::UnknownPerson(by))?;
        }
        let mut events = vec![Event::Attacked { person: id, by }];
        events.extend(self.combat_crime("assault", id, by));
        Ok(events)
    }
}
