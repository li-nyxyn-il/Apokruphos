//! Camp, rest, sleep and pack-up, with the fatigue they restore or cost.

use super::*;
use crate::favor::{Beyond, PENANCE_HOURS};
use crate::sun::WorldTime;
use crate::world::Person;

impl World {
    pub(super) fn sleep(&mut self) -> Result<Vec<Event>, CommandError> {
        // A camped party sleeps in camp (Rest); a night at an inn would
        // leave the camp standing.
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        let at = self.party_at;
        let site = self.party_site.ok_or(CommandError::NotAtAnInn)?;
        let kind = self
            .place(at)
            .and_then(|place| place.site(site))
            .map(|site| site.kind)
            .ok_or(CommandError::NotAtAnInn)?;
        let copper = match kind {
            SiteKind::Inn => INN_COPPER,
            SiteKind::Residence => 0,
            SiteKind::Gate
            | SiteKind::Temple
            | SiteKind::Nedia
            | SiteKind::Court
            | SiteKind::Palace
            | SiteKind::Market
            | SiteKind::Landmark => return Err(CommandError::NotAtAnInn),
        };
        let (paid, spent) = self.party_pays(copper);
        if !paid {
            return Err(CommandError::CannotAfford);
        }
        let on = self.date;
        let indoors = self.company_indoors();
        let outside = self.party_members();
        let outside = outside.into_iter().filter(|id| !indoors.contains(id));
        let outside: Vec<PersonId> = outside.collect();
        let mut fatigue = self.restore_at_inn(&indoors);
        // Those the inn has no bed for camp outside the town.
        fatigue.extend(self.restore_on_road(&outside));
        let resilience = self.restore_resilience(BED_RESILIENCE);
        let mut events = vec![Event::Slept {
            at,
            site,
            on,
            fatigue,
            copper,
        }];
        events.extend(resilience);
        events.extend(spent);
        events.extend(self.mend_overnight());
        // A night in a bed heals wounds a day faster (combat spec 7).
        self.heal_wounds(1, Some(&indoors), &mut events);
        let moved = self.advance(hours_as_minutes(INN_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        // Nobody keeps a watch at an inn.
        self.captives_night(false, &mut events);
        self.walk_out(&mut events);
        events.extend(self.take_levels());
        Ok(events)
    }

    /// See [`Command::DoPenance`].
    pub(super) fn do_penance(&mut self) -> Result<Vec<Event>, CommandError> {
        let events = self.atone()?;
        Ok(self.pass_hours(events, PENANCE_HOURS))
    }

    /// `events`, and what comes of the `hours` they took.
    pub(super) fn pass_hours(&mut self, mut events: Vec<Event>, hours: u32) -> Vec<Event> {
        let moved = self.advance(hours_as_minutes(hours), AdvanceKind::Spend);
        events.extend(moved.events);
        events
    }

    /// The Phionyx's gift at night: health back for the player, up to what
    /// their wounds allow.
    fn mend_overnight(&mut self) -> Option<Event> {
        let more = self.favor.gift(Beyond::Phionyx);
        let person = self.player_id()?;
        let sheet = self.people[person.index()].sheet.as_mut()?;
        let most = sheet.max_health();
        if more == 0 || sheet.health >= most {
            return None;
        }
        sheet.health = sheet.health.saturating_add(more).min(most);
        Some(Event::HealthRestored {
            person,
            health: sheet.health,
        })
    }

    /// True when every party member who has a sheet can pay for `minutes`
    /// of `activity` without falling below zero.
    pub(super) fn can_afford_fatigue(&self, activity: Activity, minutes: u32) -> bool {
        self.people
            .iter()
            .filter(|person| person.in_party)
            .filter_map(|person| Some((person, person.sheet.as_ref()?)))
            .all(|(person, sheet)| {
                let runs = self.strain_runs(person, activity, self.world_time(), minutes);
                fatigue::cost(sheet.fatigue_carry, activity, &runs) <= sheet.fatigue
            })
    }

    /// How `person` feels `minutes` of `activity` begun at `from`.
    fn strain_runs(
        &self,
        person: &Person,
        activity: Activity,
        from: WorldTime,
        minutes: u32,
    ) -> [(u32, u32); 2] {
        let sheet = person.sheet.as_ref();
        let percent = sheet.map_or(100, |sheet| sheet.road_strain_percent());
        if person.is_player() {
            self.player_strain(percent, activity, from, minutes)
        } else {
            [(percent, minutes), (percent, 0)]
        }
    }

    /// Spends `minutes` of `activity`, begun at `from`, from every party
    /// member who has a sheet. Falling below 50 sets the road rest debt.
    pub(super) fn accrue_fatigue(&mut self, activity: Activity, from: WorldTime, minutes: u32) {
        if minutes == 0 || activity.strain_per_minute() == 0 {
            return;
        }
        for index in 0..self.people.len() {
            if !self.people[index].in_party {
                continue;
            }
            let runs = self.strain_runs(&self.people[index], activity, from, minutes);
            let Some(sheet) = self.people[index].sheet.as_mut() else {
                continue;
            };
            let (left, carry) =
                fatigue::spend_runs(sheet.fatigue, sheet.fatigue_carry, activity, &runs);
            sheet.fatigue = left;
            sheet.fatigue_carry = carry;
            if sheet.fatigue < ROAD_REST_CEILING {
                sheet.road_rest_debt = true;
            }
        }
    }

    /// See [`Command::SetWatch`].
    pub(super) fn set_watch(
        &mut self,
        watcher: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        if let Some(id) = watcher {
            if !self.party_members().contains(&id) {
                return Err(CommandError::NotInParty(id));
            }
            if !self.can_burn_a_fire() {
                return Err(CommandError::WatchNeedsFire);
            }
        }
        self.watcher = watcher;
        Ok(vec![Event::WatchSet { watcher }])
    }

    /// A night on the road's worth of fatigue for `sleepers`.
    pub(super) fn restore_on_road(&mut self, sleepers: &[PersonId]) -> Vec<MemberFatigue> {
        let mut fatigue = Vec::new();
        let rate = if self.rough_halt {
            CAMP_RECOVERY_PER_MINUTE / 2
        } else {
            CAMP_RECOVERY_PER_MINUTE
        };
        for (index, person) in self.people.iter_mut().enumerate() {
            if !sleepers.contains(&PersonId(index as u32)) {
                continue;
            }
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            let current = sheet.fatigue;
            let night = recovered(rate, hours_as_minutes(REST_HOURS));
            let restored = current.saturating_add(night).min(BASE_FATIGUE);
            sheet.fatigue = if sheet.road_rest_debt {
                restored.min(ROAD_REST_CEILING.max(current))
            } else {
                restored
            };
            fatigue.push(MemberFatigue {
                person: PersonId(index as u32),
                fatigue: sheet.fatigue,
            });
        }
        fatigue
    }

    pub(super) fn restore_at_inn(&mut self, sleepers: &[PersonId]) -> Vec<MemberFatigue> {
        let mut fatigue = Vec::new();
        for (index, person) in self.people.iter_mut().enumerate() {
            if !sleepers.contains(&PersonId(index as u32)) {
                continue;
            }
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            let night = recovered(INN_RECOVERY_PER_MINUTE, hours_as_minutes(INN_HOURS));
            let restored = if sheet.fatigue < ROAD_REST_CEILING {
                sheet.fatigue.saturating_add(night).max(ROAD_REST_CEILING)
            } else {
                sheet.fatigue.saturating_add(night)
            };
            sheet.fatigue = restored.min(BASE_FATIGUE);
            sheet.road_rest_debt = false;
            fatigue.push(MemberFatigue {
                person: PersonId(index as u32),
                fatigue: sheet.fatigue,
            });
        }
        fatigue
    }

    /// Gives back up to `amount` resilience to every party member who has a
    /// sheet, never past the most they can have (a haunt lowers the
    /// player's). `None` when nobody gained any.
    fn restore_resilience(&mut self, amount: u32) -> Option<Event> {
        let mut resilience = Vec::new();
        for (index, person) in self.people.iter_mut().enumerate() {
            if !person.in_party {
                continue;
            }
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            let most = sheet.max_resilience();
            if sheet.resilience >= most {
                continue;
            }
            sheet.resilience = sheet.resilience.saturating_add(amount).min(most);
            resilience.push(MemberResilience {
                person: PersonId(index as u32),
                resilience: sheet.resilience,
            });
        }
        (!resilience.is_empty()).then_some(Event::ResilienceRestored { resilience })
    }

    /// Why no camp of any kind can be made now, whatever the ground is like.
    pub fn may_camp(&self) -> Result<(), CommandError> {
        if self.camped {
            return Err(CommandError::AlreadyCamped);
        }
        // On the road the party has left the place, even while `party_at`
        // still names it. A town or temple city only refuses a camp pitched
        // inside it.
        if !self.away()
            && self
                .place(self.party_at)
                .is_some_and(|place| matches!(place.kind, PlaceKind::Town | PlaceKind::TempleCity))
        {
            return Err(CommandError::CannotCampInTown);
        }
        Ok(())
    }

    /// Nothing is pitched any more.
    pub(crate) fn strike_camp(&mut self) {
        self.camped = false;
        self.camp = None;
        self.rough_halt = false;
        self.watcher = None;
        self.fire_until = None;
    }

    /// See [`Command::PitchCamp`].
    pub(super) fn pitch_camp(&mut self, layout: CampLayout) -> Result<Vec<Event>, CommandError> {
        self.may_camp()?;
        if !layout.holds(&self.camp_needs()) {
            return Err(CommandError::CampTooSmall);
        }
        let events = self.make_camp()?;
        self.camp = Some(layout);
        Ok(events)
    }

    /// See [`Command::RoughHalt`].
    pub(super) fn halt_rough(&mut self) -> Result<Vec<Event>, CommandError> {
        self.may_camp()?;
        self.strike_camp();
        self.camped = true;
        self.rough_halt = true;
        let mut events = vec![Event::HaltedRough {
            at: self.party_at,
            on: self.date,
            on_road: self.away(),
        }];
        if self.at_leaguestone() {
            events.push(Event::CampedAtLeaguestone);
        }
        Ok(events)
    }

    pub(super) fn make_camp(&mut self) -> Result<Vec<Event>, CommandError> {
        self.may_camp()?;
        let on = self.date;
        let at = self.party_at;
        self.strike_camp();
        self.camped = true;
        // Off the road, the camp is told as one beside the road it left.
        let mut events = if let Some(journey) = self.journey.or(self.off_road.map(|off| off.left)) {
            vec![Event::CampedOnRoad {
                from: journey.from,
                to: journey.to,
                on,
            }]
        } else {
            vec![Event::Camped { at, on }]
        };
        if self.at_leaguestone() {
            events.push(Event::CampedAtLeaguestone);
        }
        let moved = self.advance(hours_as_minutes(MAKE_CAMP_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        Ok(events)
    }

    /// Sleep in the pitched camp for [`REST_HOURS`]. This is the night:
    /// supplies are spent, consumed effects fire, fatigue is restored as on a
    /// camped road, and a fire restores resilience. The camp stays pitched. The clock moves eight hours,
    /// and the date rolls only when those hours cross midnight.
    pub(super) fn rest(&mut self) -> Result<Vec<Event>, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        let (spent_food, food_effects) = self.party_spends(ItemType::Food, 1);
        let (spent_water, water_effects) = self.party_spends(ItemType::Water, 1);
        // A rough halt lights no fire, so the wood is kept.
        let (spent_wood, wood_effects) = if self.rough_halt {
            (false, Vec::new())
        } else {
            self.party_spends(ItemType::Wood, 1)
        };
        let at = self.party_at;
        let on = self.date;
        let on_road = self.away();
        // Without a fire there is no watch to keep, and they sleep.
        self.fire_until = spent_wood.then(|| {
            self.absolute_minute() + u64::from(hours_as_minutes(REST_HOURS + EMBER_HOURS))
        });
        let awake = self.watching().filter(|_| spent_wood);
        let mut sleepers = self.party_members();
        sleepers.retain(|id| awake != Some(*id));
        self.restore_on_road(&sleepers);
        self.penalize_missing_supplies(spent_food, spent_water, spent_wood);
        let fatigue = self.member_fatigue();
        // The fire is what restores resilience: without wood there is none.
        let resilience = if spent_wood {
            self.restore_resilience(CAMP_FIRE_RESILIENCE)
        } else {
            None
        };

        let mut events = vec![Event::Rested {
            at,
            on,
            on_road,
            fatigue,
            spent_food,
            spent_water,
            spent_wood,
            rough: self.rough_halt,
        }];
        events.extend(resilience);
        events.extend(self.mend_overnight());
        events.extend(food_effects);
        events.extend(water_effects);
        events.extend(wood_effects);
        let moved = self.advance(hours_as_minutes(REST_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        self.captives_night(awake.is_some(), &mut events);
        self.walk_out(&mut events);
        events.extend(self.take_levels());
        Ok(events)
    }

    pub(super) fn pack_up(&mut self) -> Result<Vec<Event>, CommandError> {
        if !self.camped {
            return Err(CommandError::NotCamped);
        }
        let on = self.date;
        let at = self.party_at;
        let on_road = self.away();
        let rough = self.rough_halt;
        self.strike_camp();
        let mut events = vec![Event::PackedUp { at, on, on_road }];
        if rough {
            // There is nothing to pack.
            return Ok(events);
        }
        let moved = self.advance(hours_as_minutes(PACK_UP_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        Ok(events)
    }

    /// Fatigue of each party member who has a sheet, as it stands now.
    pub(super) fn member_fatigue(&self) -> Vec<MemberFatigue> {
        self.people
            .iter()
            .enumerate()
            .filter_map(|(index, person)| {
                if !person.in_party {
                    return None;
                }
                person.sheet.as_ref().map(|sheet| MemberFatigue {
                    person: PersonId(index as u32),
                    fatigue: sheet.fatigue,
                })
            })
            .collect()
    }

    /// Each missing supply hits every party member who has a sheet. A member
    /// without a sheet is skipped. The date and the sleepless streak stay put.
    pub(super) fn penalize_missing_supplies(
        &mut self,
        spent_food: bool,
        spent_water: bool,
        spent_wood: bool,
    ) {
        if spent_food && spent_water && spent_wood {
            return;
        }
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            if !spent_food {
                // Hunger leaves the last point, so that nobody is stuck
                // where they lie.
                let left = sheet.fatigue.saturating_sub(MISSING_FOOD_FATIGUE);
                sheet.fatigue = left.max(sheet.fatigue.min(1));
            }
            if !spent_water {
                sheet.health = sheet.health.saturating_sub(MISSING_WATER_HEALTH);
            }
            if !spent_wood {
                sheet.resilience = sheet.resilience.saturating_sub(MISSING_WOOD_RESILIENCE);
            }
        }
    }
}
