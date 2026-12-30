//! Camp, rest, sleep and pack-up, with the fatigue they restore or cost.

use super::*;
use crate::camp_ground::fires_with;
use crate::company::INN_BEDS;
use crate::evening::Job;
use crate::favor::{Beyond, PENANCE_HOURS};
use crate::provisions::{rations_for, Night, Portion};
use crate::staying::BED_NIGHT;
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
        if self.party_purse() >= copper {
            if let Some(word) = self.evening_word() {
                return Ok(word);
            }
        }
        let (paid, spent) = self.party_pays(copper);
        if !paid {
            return Err(CommandError::CannotAfford);
        }
        let on = self.date;
        let indoors = self.company_indoors();
        let outside = self.party_members();
        let outside = outside.into_iter().filter(|id| !indoors.contains(id));
        let outside: Vec<PersonId> = outside.collect();
        // A band has beds when the whole company does.
        let banded = self.banded(false);
        let abed = self.company().people <= INN_BEDS;
        let banded_out = if abed { 0 } else { banded };
        let mut fatigue = self.restore_at_inn(&indoors);
        let resilience = self.restore_resilience(BED_RESILIENCE);
        // Those the inn has no bed for camp outside the town, on their own
        // stores. The inn feeds the rest.
        self.feel_beds(&indoors);
        if abed {
            self.bands_feel(false, BED_NIGHT, 0);
        }
        let mut camped = Vec::new();
        let sleep_out = outside.len() as u32 + banded_out;
        if sleep_out > 0 {
            let (night, effects) = self.spend_stores(&outside, banded_out);
            self.restore_on_road(&outside, night.shelter);
            self.penalize_missing_supplies(&outside, night);
            self.feel_night(&outside, night, false);
            self.bands_feel_night(false, night, false);
            fatigue = self.member_fatigue();
            camped.push(Event::SleptOutside {
                people: sleep_out,
                night,
            });
            camped.extend(effects);
        }
        let mut events = vec![Event::Slept {
            at,
            site,
            on,
            fatigue,
            copper,
        }];
        events.extend(camped);
        events.extend(resilience);
        events.extend(spent);
        events.extend(self.mend_overnight());
        // A night in a bed heals wounds a day faster (combat spec 7).
        self.heal_wounds(1, Some(&indoors), &mut events);
        let moved = self.advance(hours_as_minutes(INN_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        // Nobody keeps a watch at an inn.
        self.captives_night(false, &mut events);
        self.evening_spent_at = None;
        self.morning_partings(&mut events);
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

    /// What the night takes from the stores for `people`, and for so many
    /// `banded` ones besides, and what comes of their using it.
    fn spend_stores(&mut self, people: &[PersonId], banded: u32) -> (Night, Vec<Event>) {
        let count = (people.len() as u32).saturating_add(banded);
        // A rough halt lights no fire, so the wood is kept, and puts up no
        // tents.
        let (fires, shelter) = if self.rough_halt {
            (0, Portion::default())
        } else {
            let fires = fires_with(count, self.apart_at_the_fire(people));
            (fires, self.shelter_for(count))
        };
        let player = Vec::from_iter(self.player_id());
        let rations = rations_for(count, self.seatless());
        let (food, mut events) = self.party_spends(ItemType::Food, rations, people);
        let (water, more) = self.party_spends(ItemType::Water, rations, people);
        events.extend(more);
        let (wood, more) = self.party_spends(ItemType::Wood, fires, &player);
        events.extend(more);
        let night = Night {
            food,
            water,
            wood,
            shelter,
        };
        (night, events)
    }

    /// A night on the road's worth of fatigue for `sleepers`, up to half of
    /// it lost where some of the company sleep in the open for want of tents.
    pub(crate) fn restore_on_road(
        &mut self,
        sleepers: &[PersonId],
        shelter: Portion,
    ) -> Vec<MemberFatigue> {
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
            let night = night - shelter.cost(night.div_ceil(2));
            // A scout is out for half of it.
            let night = match person.camp_job {
                Some(Job::Scout) if !self.rough_halt => night / 2,
                _ => night,
            };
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
        let stands = self.standing_camp.as_ref().is_some_and(|c| c.pitched);
        if stands && self.camp_is_near().is_some() {
            return Err(CommandError::CampIsNear);
        }
        Ok(())
    }

    /// Nothing is pitched any more.
    pub(crate) fn strike_camp(&mut self) {
        self.camped = false;
        self.camp = None;
        self.rough_halt = false;
        self.end_work();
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
        events.extend(self.evening_word().unwrap_or_default());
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
        if let Some(word) = self.evening_word() {
            return Ok(word);
        }
        let kept = self.watch_is_kept();
        let mut everyone = self.party_members();
        everyone.extend(self.captives());
        let (night, effects) = self.spend_stores(&everyone, self.banded(false));
        let fire = night.wood.had > 0;
        let at = self.party_at;
        let on = self.date;
        let on_road = self.away();
        // Without a fire there is no watch to keep, and they sleep.
        self.fire_until = fire.then(|| {
            self.absolute_minute() + u64::from(hours_as_minutes(REST_HOURS + EMBER_HOURS))
        });
        let awake = if fire { self.watchers() } else { Vec::new() };
        let mut sleepers = self.party_members();
        sleepers.retain(|id| !awake.contains(id));
        self.restore_on_road(&sleepers, night.shelter);
        let party = self.party_members();
        self.penalize_missing_supplies(&party, night);
        self.feel_night(&party, night, self.rough_halt);
        self.bands_feel_night(false, night, self.rough_halt);
        let fatigue = self.member_fatigue();
        // The fire is what restores resilience: where some sit without one
        // there is none.
        let resilience = if fire && night.wood.is_full() {
            self.restore_resilience(CAMP_FIRE_RESILIENCE)
        } else {
            None
        };

        let mut events = vec![Event::Rested {
            at,
            on,
            on_road,
            fatigue,
            night,
            rough: self.rough_halt,
        }];
        events.extend(resilience);
        events.extend(self.mend_overnight());
        events.extend(effects);
        self.work_the_night(night, &mut events);
        let moved = self.advance(hours_as_minutes(REST_HOURS), AdvanceKind::Spend);
        events.extend(moved.events);
        self.captives_night(fire && kept, &mut events);
        self.evening_spent_at = None;
        events.extend(self.scout_reports());
        self.morning_partings(&mut events);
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

    /// Each supply that ran short costs everyone in `people` who has a sheet
    /// their share of what going without costs ([`Portion::cost`]). A member
    /// without a sheet is skipped. The date and the sleepless streak stay put.
    /// On a rough halt there is no fire at all.
    pub(crate) fn penalize_missing_supplies(&mut self, people: &[PersonId], night: Night) {
        let hunger = night.food.cost(MISSING_FOOD_FATIGUE);
        let thirst = night.water.cost(MISSING_WATER_HEALTH);
        let cold = if self.rough_halt {
            MISSING_WOOD_RESILIENCE
        } else {
            night.wood.cost(MISSING_WOOD_RESILIENCE)
        };
        for id in people {
            let Some(sheet) = self.people[id.index()].sheet.as_mut() else {
                continue;
            };
            // Hunger leaves the last point, so that nobody is stuck where
            // they lie.
            let left = sheet.fatigue.saturating_sub(hunger);
            sheet.fatigue = left.max(sheet.fatigue.min(1));
            sheet.health = sheet.health.saturating_sub(thirst);
            sheet.resilience = sheet.resilience.saturating_sub(cold);
        }
    }
}
