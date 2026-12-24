//! Attacks and killings outside a fight, and the crimes they make.

use super::*;

/// The key of the crime kind for a companion who died in the player's
/// company and not by the player's hand.
pub(crate) const LOST_COMPANION: &str = "lost";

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

    /// The Lines of a companion who died in the player's company hold it
    /// against the player: less than a murder, and no matter for the law, so
    /// the county records nothing.
    fn record_loss(&mut self, companion: PersonId) -> Vec<Event> {
        let Some(player) = self.player_id() else {
            return Vec::new();
        };
        let lines: Vec<_> = self
            .recording_factions(Some(companion), None)
            .into_iter()
            .filter(|(faction, ..)| {
                self.faction(faction)
                    .is_some_and(|f| f.kind == FactionKind::Line)
            })
            .collect();
        let report = CrimeReport {
            kind: LOST_COMPANION.to_string(),
            offender: player,
            victim: Some(companion),
            place: Some(self.party_at),
        };
        self.record_crime_with(report, lines).unwrap_or_default()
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
        if self.is_essential(id) {
            return Err(CommandError::Essential(id));
        }
        Ok(self.die(id, by, true))
    }

    /// True for someone nobody may kill ([`World::essential`]).
    pub fn is_essential(&self, id: PersonId) -> bool {
        self.person(id)
            .is_some_and(|person| self.essential.contains(&person.key))
    }

    /// `id` dies, at the hands of `by` when somebody killed them. Everyone
    /// but the Pylgrym who dies, dies here. A killing by the player is murder
    /// when it is `a_crime`. When a companion dies in any other way, their
    /// Line holds it against the player whose company they died in.
    pub(crate) fn die(&mut self, id: PersonId, by: Option<PersonId>, a_crime: bool) -> Vec<Event> {
        let today = self.date;
        let near = self.dies_near(id);
        let person = &mut self.people[id.index()];
        let companion = std::mem::replace(&mut person.in_party, false);
        let in_camp = std::mem::replace(&mut person.at_camp, false);
        person.dead = true;
        person.stays_back = false;
        person.service = None;
        person.died_on = Some(today);
        person.recruitable = false;
        person.captive = None;
        person.sold = None;
        let name = person.name.clone();
        if self.conversation == Some(id) {
            self.conversation = None;
            self.conversation_node = None;
            self.conversation_hub = None;
        }
        self.npc_walks.remove(&id);
        let mut events = vec![Event::Killed { person: id, by }];
        let slain = by.is_some() && by == self.player_id();
        if near {
            self.leave_body(id, companion, slain);
        }
        if slain {
            events.extend(self.great_tale(id, "killed", "", crate::Tone::Feared));
        }
        if a_crime {
            events.extend(self.combat_crime("murder", id, by));
        }
        if (companion || in_camp) && !slain {
            self.lose(id);
        }
        if in_camp {
            self.keep_animals_of(id, true);
        }
        if companion {
            self.feel_death();
            // PLACEHOLDER words.
            events.extend(self.journal_line(format!("{name} is dead.")));
            // In a fight their horse is still under them, and is settled
            // when it ends.
            if self.fight.is_none() {
                self.keep_animals_of(id, false);
                events.extend(self.settle_animals());
            }
            if by.is_none() || by != self.player_id() {
                events.extend(self.record_loss(id));
            }
        }
        events
    }

    /// See [`Command::BeginFight`].
    pub(super) fn player_attacks(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        self.living_npc(id)?;
        if self.people[id.index()].in_party {
            return Err(CommandError::AlreadyInParty);
        }
        // A captive is never nearby: they are bound, and not to be fought.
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
