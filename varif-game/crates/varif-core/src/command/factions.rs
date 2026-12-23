//! Joining, leaving and forming factions, roles, hostility and crimes.

use super::*;

/// The role whose holder follows a dead head.
const HEIR: &str = "heir";

/// How many days a death takes to be known, and answered with an heir.
/// PLACEHOLDER.
const NEWS_DAYS: u32 = 10;

impl World {
    /// See [`Command::JoinFaction`].
    pub(super) fn join_faction(
        &mut self,
        faction: FactionId,
        role: Option<RoleId>,
    ) -> Result<Vec<Event>, CommandError> {
        let def = self
            .faction(&faction)
            .ok_or_else(|| CommandError::UnknownFaction(faction.clone()))?;
        if !def.joinable || !def.active {
            return Err(CommandError::NotJoinable(faction));
        }
        let player = self.player_index()?;
        if self.sheet_mut(player)?.belongs_to(&faction) {
            return Err(CommandError::AlreadyMember(faction));
        }
        let mut trial = self.clone();
        trial.sheet_mut(player)?.secondary.push(faction.clone());
        let mut events = vec![Event::JoinedFaction {
            faction: faction.clone(),
            role: role.clone(),
        }];
        if let Some(role) = role {
            events.extend(trial.assign_role(faction, role, PersonId(player as u32))?);
        }
        *self = trial;
        Ok(events)
    }

    /// See [`Command::LeaveFaction`].
    pub(super) fn leave_faction(&mut self, faction: FactionId) -> Result<Vec<Event>, CommandError> {
        let player = self.player_index()?;
        let id = PersonId(player as u32);
        let sheet = self.sheet_mut(player)?;
        if !sheet.secondary.contains(&faction) {
            return Err(CommandError::NotInFaction(faction));
        }
        sheet.secondary.retain(|f| f != &faction);
        let mut events = Vec::new();
        if self.heads.get(&faction) == Some(&id) {
            self.heads.remove(&faction);
            events.push(Event::FactionHeadChanged {
                faction: faction.clone(),
                head: None,
            });
        }
        if let Some(roles) = self.role_holders.get_mut(&faction) {
            for (role, holders) in roles.iter_mut() {
                if holders.contains(&id) {
                    holders.retain(|h| *h != id);
                    events.push(Event::RoleRemoved {
                        faction: faction.clone(),
                        role: role.clone(),
                        person: id,
                    });
                }
            }
        }
        events.insert(0, Event::LeftFaction { faction });
        Ok(events)
    }

    /// See [`Command::FormFaction`]. A stub: see the command.
    pub(super) fn form_faction(
        &mut self,
        key: String,
        name: String,
        kind: FactionKind,
        parent: Option<FactionId>,
    ) -> Result<Vec<Event>, CommandError> {
        let good = !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        let id = FactionId::new(key.clone());
        if !good || self.faction(&id).is_some() {
            return Err(CommandError::BadFactionKey(key));
        }
        if let Some(parent) = &parent {
            if self.faction(parent).is_none() {
                return Err(CommandError::UnknownFaction(parent.clone()));
            }
        }
        let player = self.player_index()?;
        let mut faction = Faction::new(id.clone(), name, false);
        faction.kind = kind;
        faction.parent = parent;
        self.factions.push(faction);
        self.sheet_mut(player)?.secondary.push(id.clone());
        self.heads.insert(id.clone(), PersonId(player as u32));
        Ok(vec![
            Event::FactionFormed {
                faction: id.clone(),
            },
            Event::FactionHeadChanged {
                faction: id,
                head: Some(PersonId(player as u32)),
            },
        ])
    }

    pub(crate) fn set_hostility(
        &mut self,
        from: FactionId,
        toward: FactionId,
        index: u32,
    ) -> Result<Vec<Event>, CommandError> {
        if from == toward {
            return Err(CommandError::HostilityTowardItself);
        }
        if !(MIN_HOSTILITY..=MAX_HOSTILITY).contains(&index) {
            return Err(CommandError::IndexOutOfRange);
        }
        for faction in [&from, &toward] {
            if self.faction(faction).is_none() {
                return Err(CommandError::UnknownFaction(faction.clone()));
            }
        }
        self.hostility.set(&from, &toward, index);
        Ok(vec![Event::HostilityChanged {
            from,
            toward,
            index,
        }])
    }

    pub(super) fn set_faction_head(
        &mut self,
        faction: FactionId,
        person: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        if self.faction(&faction).is_none() {
            return Err(CommandError::UnknownFaction(faction));
        }
        match person {
            Some(id) => {
                let who = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
                let member = who.sheet.as_ref().is_some_and(|s| s.belongs_to(&faction));
                if !member {
                    return Err(CommandError::NotAMember {
                        faction,
                        person: id,
                    });
                }
                self.heads.insert(faction.clone(), id);
            }
            None => {
                self.heads.remove(&faction);
            }
        }
        Ok(vec![Event::FactionHeadChanged {
            faction,
            head: person,
        }])
    }

    pub(super) fn assign_role(
        &mut self,
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    ) -> Result<Vec<Event>, CommandError> {
        let def = self
            .faction(&faction)
            .ok_or_else(|| CommandError::UnknownFaction(faction.clone()))?;
        let head_role = def.head_role();
        let role_def = def.role(&role).ok_or_else(|| CommandError::UnknownRole {
            faction: faction.clone(),
            role: role.clone(),
        })?;
        if role == head_role {
            return self.set_faction_head(faction, Some(person));
        }
        let who = self
            .person(person)
            .ok_or(CommandError::UnknownPerson(person))?;
        if !who.sheet.as_ref().is_some_and(|s| s.belongs_to(&faction)) {
            return Err(CommandError::NotAMember { faction, person });
        }
        let held = self.holders(&faction, &role);
        if held.contains(&person) {
            return Ok(Vec::new());
        }
        if role_def.unique {
            if let Some(&holder) = held.first() {
                return Err(CommandError::RoleTaken {
                    faction,
                    role,
                    holder,
                });
            }
        }
        self.role_holders
            .entry(faction.clone())
            .or_default()
            .entry(role.clone())
            .or_default()
            .push(person);
        Ok(vec![Event::RoleAssigned {
            faction,
            role,
            person,
        }])
    }

    pub(super) fn remove_role(
        &mut self,
        faction: FactionId,
        role: RoleId,
        person: PersonId,
    ) -> Result<Vec<Event>, CommandError> {
        let def = self
            .faction(&faction)
            .ok_or_else(|| CommandError::UnknownFaction(faction.clone()))?;
        if def.role(&role).is_none() {
            return Err(CommandError::UnknownRole { faction, role });
        }
        if role == def.head_role() {
            if self.head_of(&faction) != Some(person) {
                return Err(CommandError::DoesNotHoldRole {
                    faction,
                    role,
                    person,
                });
            }
            return self.set_faction_head(faction, None);
        }
        let removed = match self.role_holders.get_mut(&faction) {
            Some(roles) => {
                let removed = roles.get_mut(&role).is_some_and(|people| {
                    let before = people.len();
                    people.retain(|p| *p != person);
                    people.len() != before
                });
                roles.retain(|_, people| !people.is_empty());
                removed
            }
            None => false,
        };
        self.role_holders.retain(|_, roles| !roles.is_empty());
        if !removed {
            return Err(CommandError::DoesNotHoldRole {
                faction,
                role,
                person,
            });
        }
        Ok(vec![Event::RoleRemoved {
            faction,
            role,
            person,
        }])
    }

    pub(super) fn set_faction_active(
        &mut self,
        faction: FactionId,
        active: bool,
    ) -> Result<Vec<Event>, CommandError> {
        let entry = self
            .factions
            .iter_mut()
            .find(|f| f.id == faction)
            .ok_or_else(|| CommandError::UnknownFaction(faction.clone()))?;
        if entry.active == active {
            return Ok(Vec::new());
        }
        entry.active = active;
        Ok(vec![Event::FactionActiveChanged { faction, active }])
    }

    pub(super) fn record_crime(&mut self, report: CrimeReport) -> Result<Vec<Event>, CommandError> {
        let place = report
            .place
            .or_else(|| self.person(report.offender).map(|p| p.at));
        let recorders = self.recording_factions(report.victim, place);
        self.record_crime_with(report, recorders)
    }

    /// Records a crime with these factions, each with the victim's role
    /// there and its weight.
    pub(crate) fn record_crime_with(
        &mut self,
        report: CrimeReport,
        recorders: Vec<(FactionId, Option<RoleId>, u32)>,
    ) -> Result<Vec<Event>, CommandError> {
        let kind = self
            .crime_kinds
            .iter()
            .find(|k| k.key == report.kind)
            .cloned()
            .ok_or_else(|| CommandError::UnknownCrimeKind(report.kind.clone()))?;
        let offender = self
            .person(report.offender)
            .ok_or(CommandError::UnknownPerson(report.offender))?;
        let place = match report.place {
            Some(place) => {
                self.place(place).ok_or(CommandError::UnknownPlace(place))?;
                Some(place)
            }
            None => Some(offender.at),
        };
        if let Some(victim) = report.victim {
            self.person(victim)
                .ok_or(CommandError::UnknownPerson(victim))?;
        }
        let charged_to = self.charged_to(report.offender);
        let at = self.absolute_hour();
        let mut events = Vec::new();
        for (faction, victim_role, role_weight) in recorders {
            let id = CrimeId(self.crimes.len() as u32);
            let weight = (u64::from(kind.severity) * u64::from(role_weight) / 100) as u32;
            self.crimes.push(CrimeRecord {
                id,
                kind: kind.key.clone(),
                offender: report.offender,
                victim: report.victim,
                faction: faction.clone(),
                victim_role,
                charged_to: charged_to.clone(),
                place,
                at,
                weight,
                status: CrimeStatus::Open,
                served: false,
            });
            events.push(Event::CrimeRecorded {
                id,
                faction,
                offender: report.offender,
                victim: report.victim,
                kind: kind.key.clone(),
                weight,
            });
        }
        Ok(events)
    }

    pub(crate) fn resolve_crime(
        &mut self,
        id: CrimeId,
        status: CrimeStatus,
    ) -> Result<Vec<Event>, CommandError> {
        let record = self
            .crimes
            .get_mut(id.0 as usize)
            .ok_or(CommandError::UnknownCrime(id))?;
        if record.status != CrimeStatus::Open {
            return Err(CommandError::CrimeNotOpen(id));
        }
        if status == CrimeStatus::Open {
            return Ok(Vec::new());
        }
        record.status = status;
        Ok(vec![Event::CrimeResolved { id, status }])
    }

    /// Fills the seats of the dead, once the news of a death is
    /// [`NEWS_DAYS`] old: a faction's head is followed by the living holder
    /// of its [`HEIR`] role, or by nobody, and any other role falls vacant.
    /// Run each midnight. Until then the dead keep their seats, and a head
    /// who died before a save kept the day is replaced at the next midnight.
    pub(super) fn settle_seats(&mut self, events: &mut Vec<Event>) {
        let heard = |id: PersonId| {
            self.person(id).is_some_and(|p| {
                p.dead
                    && p.died_on
                        .is_none_or(|day| self.date.days_since(day) >= NEWS_DAYS)
            })
        };
        let heads: Vec<(FactionId, PersonId)> = self
            .heads
            .iter()
            .filter(|(_, head)| heard(**head))
            .map(|(faction, head)| (faction.clone(), *head))
            .collect();
        let vacated: Vec<(FactionId, RoleId, PersonId)> = self
            .role_holders
            .iter()
            .flat_map(|(faction, roles)| {
                roles.iter().flat_map(move |(role, people)| {
                    people
                        .iter()
                        .map(move |person| (faction.clone(), role.clone(), *person))
                })
            })
            .filter(|(_, _, person)| heard(*person))
            .collect();
        for (faction, role, person) in vacated {
            events.extend(self.remove_role(faction, role, person).unwrap_or_default());
        }
        let heir_role = RoleId::new(HEIR);
        for (faction, _) in heads {
            let heir = self
                .holders(&faction, &heir_role)
                .into_iter()
                .find(|id| self.person(*id).is_some_and(|p| !p.dead));
            if let Some(heir) = heir {
                let gone = self.remove_role(faction.clone(), heir_role.clone(), heir);
                events.extend(gone.unwrap_or_default());
            }
            events.extend(self.set_faction_head(faction, heir).unwrap_or_default());
        }
    }
}
