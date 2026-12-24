//! Who travels with the player: recruiting, joining and dismissing.

use super::*;
use crate::world::Shunned;

impl World {
    pub(super) fn recruit(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        self.join(id, false)
    }

    /// Takes `id` into the party. `anyway` skips the check that they are
    /// recruitable, for the dialogue action. What joining overwrites is set
    /// aside for [`World::dismiss`], and a dismissed mark is cleared. With no
    /// room among those who go with the player, they stay with the company.
    pub(crate) fn join(&mut self, id: PersonId, anyway: bool) -> Result<Vec<Event>, CommandError> {
        let at = self.party_at;
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_of_company() {
            return Err(CommandError::AlreadyInParty);
        }
        if self.current_site_of(person).map(|(place, _)| place) != Some(at) {
            return Err(CommandError::NotHere);
        }
        if !anyway && !person.recruitable {
            return Err(CommandError::NotRecruitable);
        }
        // Someone who comes back after being sent away has had their weapon.
        let brings_arms = !person.dismissed;
        self.npc_walks.remove(&id);
        if brings_arms {
            self.take_up_arms(id);
        }
        let stays_back = !self.room_to_go();
        let person = &mut self.people[id.index()];
        person.stays_back = stays_back;
        person.captive = None;
        person.before_joining = Some(BeforeJoining {
            role: person.sheet.as_ref().map(|sheet| sheet.role),
            primary: person.sheet.as_ref().map(|sheet| sheet.primary.clone()),
            secondary: person
                .sheet
                .as_ref()
                .map(|sheet| sheet.secondary.clone())
                .unwrap_or_default(),
            recruitable: person.recruitable,
            at: person.at,
            site: person.site,
        });
        person.dismissed = false;
        person.stay = None;
        person.homeward = None;
        person.in_party = true;
        person.recruitable = false;
        if let Some(sheet) = &mut person.sheet {
            let attitude = sheet
                .role
                .attitude()
                .unwrap_or(crate::character::BASE_ATTITUDE);
            sheet.role = Role::Npc {
                follower: true,
                attitude,
            };
            sheet.adopt_player_faction();
        }
        self.begin_service(id);
        let mut events = vec![Event::Recruited {
            person: id,
            at,
            on: self.date,
        }];
        events.extend(self.settle_animals());
        events.extend(self.pay_for_their_company(id));
        Ok(events)
    }

    /// Those who shun `id` think less of the player from now on, once.
    fn pay_for_their_company(&mut self, id: PersonId) -> Vec<Event> {
        let shunned = std::mem::take(&mut self.people[id.index()].shunned_by);
        let mut events = Vec::new();
        for Shunned { faction, by } in shunned {
            let now = self.base_hostility_toward(&faction, &FactionId::PLAYER);
            let index = now.saturating_sub(by);
            if let Ok(changed) = self.set_hostility(faction, FactionId::PLAYER, index) {
                events.extend(changed);
            }
        }
        events
    }

    /// Takes `id` into the party from wherever they are: they are stood
    /// beside it first, so that joining finds them here. Their post and
    /// schedule are put back afterwards, so a dismissal sends them home, and
    /// a refusal changes nothing.
    pub(crate) fn join_from_afar(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        let (at, site) = (self.party_at, self.party_site);
        let p = &mut self.people[id.index()];
        let (was_at, was_site) = (p.at, p.site);
        let schedule = std::mem::take(&mut p.schedule);
        let (stay, homeward) = (p.stay.take(), p.homeward.take());
        p.at = at;
        p.site = site;
        // Someone sold is nowhere to be met until they are had back.
        let (sold, was_hidden) = (p.sold.take(), p.out_of_sight);
        if let Some(sold) = &sold {
            p.out_of_sight = sold.from_the_road;
        }
        let walk = self.npc_walks.remove(&id);
        let joined = self.join(id, true);
        let p = &mut self.people[id.index()];
        p.schedule = schedule;
        match &joined {
            Ok(_) => {
                if let Some(before) = p.before_joining.as_mut() {
                    before.at = was_at;
                    before.site = was_site;
                }
            }
            Err(_) => {
                p.at = was_at;
                p.site = was_site;
                p.stay = stay;
                p.homeward = homeward;
                p.sold = sold;
                p.out_of_sight = was_hidden;
                if let Some(walk) = walk {
                    self.npc_walks.insert(id, walk);
                }
            }
        }
        joined
    }

    /// Sends the follower `id` away, through the dialogue action only.
    ///
    /// They leave the party and are marked dismissed. What joining set aside
    /// comes back: whether they were a follower (their attitude stays as it
    /// is now), their factions, whether they were recruitable, and their
    /// stored post. Their schedule was kept while they followed. They stay
    /// where they were dismissed until its span next changes. Someone who
    /// followed from the start has nothing set aside, so they stop following
    /// and let go of the player's faction, which following gave them
    /// (Casimir, 21 Dec 2026: Donold goes back to the Audsens).
    pub(crate) fn dismiss(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        if !person.is_of_company() {
            return Err(CommandError::NotFollowing);
        }
        let from_camp = person.at_camp;
        let (at, site) = self.where_they_part(id);

        let person = &mut self.people[id.index()];
        person.in_party = false;
        person.stays_back = false;
        person.camp_job = None;
        person.service = None;
        person.leaving = false;
        person.dismissed = true;
        let before = person.before_joining.take();
        if let Some(sheet) = &mut person.sheet {
            let attitude = sheet
                .role
                .attitude()
                .unwrap_or(crate::character::BASE_ATTITUDE);
            let follower = before
                .as_ref()
                .and_then(|before| before.role)
                .is_some_and(|role| role.is_follower());
            sheet.role = Role::Npc { follower, attitude };
            match &before {
                Some(before) => {
                    if let Some(primary) = &before.primary {
                        sheet.primary = primary.clone();
                    }
                    sheet.secondary = before.secondary.clone();
                }
                None => sheet.secondary.retain(|f| *f != FactionId::PLAYER),
            }
        }
        match before {
            Some(before) => {
                person.recruitable = before.recruitable;
                person.at = before.at;
                person.site = before.site;
            }
            None => {
                person.at = at;
                person.site = site;
            }
        }
        let home = self.sent_home(id);
        self.people[id.index()].at_camp = false;
        self.keep_animals_of(id, from_camp);
        Ok(vec![Event::Dismissed {
            person: id,
            at,
            home,
            on: self.date,
        }])
    }

    /// See [`crate::Action::GoOnAlone`].
    pub(crate) fn go_on_alone(&mut self, id: PersonId) -> Result<Vec<Event>, CommandError> {
        if !self.can_part() {
            return Err(CommandError::CannotPart);
        }
        self.dismiss(id)?;
        if self.conversation == Some(id) {
            self.conversation = None;
            self.conversation_node = None;
            self.conversation_hub = None;
        }
        let person = &mut self.people[id.index()];
        person.out_of_sight = true;
        person.homeward = None;
        person.recruitable = false;
        Ok(vec![Event::WentOnAlone { person: id }])
    }

    /// Where someone who goes their own way sets out from: the standing camp
    /// for those in it, and otherwise where the party is.
    fn where_they_part(&self, id: PersonId) -> (PlaceId, Option<SiteId>) {
        let camp = self.standing_camp.as_ref();
        match camp.filter(|_| self.people[id.index()].at_camp) {
            Some(camp) => (camp.stands.at, camp.stands.site),
            None => (self.party_at, self.party_site),
        }
    }

    /// `id` sets off home from where they are with the party, or in its camp.
    /// Returns where home is.
    pub(crate) fn sent_home(&mut self, id: PersonId) -> PlaceId {
        let (at, site) = self.where_they_part(id);
        let (hour, minute) = (self.absolute_hour(), self.absolute_minute());
        let person = &mut self.people[id.index()];
        // Home is where the schedule has them now (the end of the road, if
        // it has them travelling), or else the post just given back.
        let (home, home_site) = match person.schedule.at(hour) {
            Some(whereabouts) => match whereabouts.on_the_road {
                Some(leg) => (leg.to, None),
                None => (whereabouts.place, whereabouts.site),
            },
            None => (person.at, person.site),
        };
        person.stay = None;
        person.homeward = Some(Homeward {
            from: at,
            from_site: site,
            to: home,
            to_site: home_site,
            since: minute,
        });
        home
    }
}
