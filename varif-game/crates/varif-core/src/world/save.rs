//! Saving and reading the world, settling it after a read, and its clock.

use super::*;

impl World {
    /// Writes the whole world as text, for saving.
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())
    }

    /// Reads a world written by [`World::to_ron`].
    pub fn from_ron(text: &str) -> Result<World, String> {
        let text = crate::save::respell_people(text);
        let mut world: World = ron::from_str(&text).map_err(|e| e.to_string())?;
        world.settle_after_reading();
        Ok(world)
    }

    /// Brings a world just read from text up to date: the clock folded into
    /// range, a sky for a save from before there was one, and followers given
    /// the player's faction.
    pub(crate) fn settle_after_reading(&mut self) {
        self.settle_clock();
        if self.sky.is_empty() {
            // A save from before the sky existed has no seed left to read, so
            // the sky is seeded from where the world's stream stands.
            self.sky = Sky::new(self.rng.clone().next_u64());
        }
        if self.game_seed.is_none() {
            // A save from before the game seed was kept: derive one once from
            // where the stream stands. It is saved from now on, so later
            // loads keep the same one.
            self.game_seed = Some(self.rng.clone().next_u64());
        }
        self.grant_follower_factions();
        for sheet in self.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            drop_repeated_tongues(&mut sheet.tongues);
        }
        self.give_old_party_its_horses();
        self.give_old_party_its_means();
        self.give_old_player_a_map();
        self.renew_old_weapons();
    }

    /// Brings the towns of a world read from a save up to `today`'s: a grid
    /// repainted since the save, and any site added with it. Whoever was in
    /// such a town, or in open country it now covers, stands at the site they
    /// were at or else at its gate. True when the party was moved, so where
    /// a save says it stood on the ground no longer holds.
    pub fn take_towns_of(&mut self, today: &World) -> bool {
        let mut moved = false;
        for index in 0..self.places.len() {
            let id = PlaceId(index as u32);
            let place = &mut self.places[index];
            let Some(now) = today.places.iter().find(|now| now.key == place.key) else {
                continue;
            };
            if now.grid.is_none() || place.grid == now.grid {
                continue;
            }
            place.grid = now.grid.clone();
            place.sites = now.sites.clone();
            let place = &self.places[index];
            self.npc_walks.retain(|person, _| {
                let person = self.people.get(person.index());
                person.is_none_or(|person| person.at != id)
            });
            self.npc_stood.retain(|_, stood| stood.place != id);
            let covered = self.off_road.is_some_and(|off| {
                let grid = place.grid.as_ref().expect("it was just given one");
                let from = grid.origin_cell();
                let (x, y) = (off.cell.x - from.x, off.cell.y - from.y);
                (0..grid.width() as i32).contains(&x) && (0..grid.depth() as i32).contains(&y)
            });
            let inside = self.party_at == id && self.off_road.is_none() && self.journey.is_none();
            if !(inside || covered && !self.camped && self.fight.is_none()) {
                continue;
            }
            let site = self.party_site.filter(|_| inside);
            let site = site.or_else(|| place.gate_for(None));
            self.party_pos = site
                .and_then(|site| place.site_cell(site))
                .map(CellPos::at_cell);
            self.party_site = site;
            self.party_at = id;
            self.off_road = None;
            self.town_walk = None;
            moved = true;
        }
        moved
    }

    /// Gives the player of a save from before the travel map was an item
    /// theirs, so that they can still plan their way.
    fn give_old_player_a_map(&mut self) {
        if std::mem::replace(&mut self.map_carried, true) || self.carries_map() {
            return;
        }
        let player = self.player_id();
        let sheet = player.and_then(|id| self.people.get_mut(id.index())?.sheet.as_mut());
        if let Some(sheet) = sheet {
            sheet.carry(crate::provisions::map_item());
        }
    }

    /// Gives the party of a save from before animals had owners the horses
    /// it had: those that had been in a fight as they were, dead ones too,
    /// and a fresh one to each other member if it was riding.
    pub(super) fn give_old_party_its_horses(&mut self) {
        let mut had = std::mem::take(&mut self.old_horses);
        if std::mem::replace(&mut self.animals_owned, true) {
            return;
        }
        let horse = crate::mob::MobId::new(crate::mob::HORSE);
        let Some(def) = crate::mob::mob(&horse) else {
            return;
        };
        if self.travel_mode == TravelMode::Horse {
            for id in self.party_members() {
                had.entry(id)
                    .or_insert_with(|| crate::mob::Condition::fresh(def));
            }
        }
        for (owner, condition) in had {
            if owner.index() < self.people.len() {
                self.animals.push(crate::mob::Animal {
                    name: crate::mob::animal_name(&self.animals),
                    mob: horse.clone(),
                    owner,
                    condition,
                });
            }
        }
    }

    /// Folds extra hours and minutes into the date, so the clock stays at
    /// hour 0–23 and minute 0–59.
    pub(super) fn settle_clock(&mut self) {
        let total = u64::from(self.hour) * u64::from(MINUTES_PER_HOUR) + u64::from(self.minute);
        let day = u64::from(MINUTES_PER_DAY);
        let days = (total / day) as u32;
        let rest = total % day;
        self.hour = (rest / u64::from(MINUTES_PER_HOUR)) as u32;
        self.minute = (rest % u64::from(MINUTES_PER_HOUR)) as u32;
        if days > 0 {
            self.date = self.date.plus_days(days);
        }
    }

    /// Minutes from now until the next midnight. At midnight itself this is
    /// a full day, so a check never lands on a zero-length step.
    pub(crate) fn minutes_until_midnight(&self) -> u32 {
        let now = self
            .hour
            .saturating_mul(MINUTES_PER_HOUR)
            .saturating_add(self.minute);
        MINUTES_PER_DAY.saturating_sub(now).max(1)
    }

    /// Hours from hour 0 of year 0 to the current date and hour.
    ///
    /// The minute within the hour is ignored. Schedule lookup uses this and
    /// does not tick any NPC.
    pub fn absolute_hour(&self) -> u64 {
        let days =
            u64::from(self.date.year) * u64::from(DAYS_PER_YEAR) + u64::from(self.date.day_of_year);
        days * u64::from(HOURS_PER_DAY) + u64::from(self.hour)
    }
}
