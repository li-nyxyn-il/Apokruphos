//! Meeting, moving and sending for a standing camp, and its days and paydays.

use super::*;

impl World {
    /// The walk back to the camp, when the party is within [`CAMP_REACH`] of
    /// it and it is not on its way elsewhere.
    pub fn camp_is_near(&self) -> Option<GameMinutes> {
        let camp = self.standing_camp.as_ref()?;
        let gone = |coming: Coming| self.absolute_minute() >= coming.sets_out;
        if camp.coming.is_some_and(gone) {
            return None;
        }
        let apart = camp.stands.apart(&self.standpoint())?;
        (apart <= CAMP_REACH).then(|| GameMinutes::new(apart.walk_minutes()))
    }

    /// See [`Command::JoinCamp`].
    pub(crate) fn join_camp(&mut self) -> Result<Vec<Event>, CommandError> {
        if self.standing_camp.is_none() {
            return Err(CommandError::NoCampStands);
        }
        if self.camped {
            return Err(CommandError::StillCamped);
        }
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        let walk = self.camp_is_near().ok_or(CommandError::CampNotNear)?;
        let mut events = Vec::new();
        if !walk.is_zero() {
            events.extend(self.advance(walk.minutes(), AdvanceKind::Spend).events);
        }
        // Something may have come of the time it took.
        if self.fight.is_some() || self.is_held() || self.camp_is_near().is_none() {
            return Ok(events);
        }
        self.meet_camp(&mut events);
        Ok(events)
    }

    /// The party and the camp are one company again, where the camp is.
    pub(super) fn meet_camp(&mut self, events: &mut Vec<Event>) {
        let people = self.camp_people();
        let Some(camp) = self.standing_camp.take() else {
            return;
        };
        self.stand_at(&camp.stands);
        if camp.pitched {
            self.strike_camp();
            self.camped = true;
            self.camp = camp.layout;
        }
        for person in self.people.iter_mut().filter(|person| person.at_camp) {
            person.at_camp = false;
            person.in_party = !person.dead;
            person.at = camp.stands.at;
        }
        for band in &mut self.hired_bands {
            band.at_camp = false;
        }
        self.animals.extend(camp.animals);
        self.give_to_player(camp.stores);
        events.push(Event::CampJoined {
            people: people.len() as u32 + self.banded(false),
            pitched: camp.pitched,
        });
        for News {
            person,
            cause,
            gone,
        } in camp.news
        {
            events.push(match (gone, cause) {
                (false, Some(cause)) => Event::WarnedAtCamp { person, cause },
                _ => Event::WalkedOut { person, cause },
            });
        }
        events.extend(camp.band_news.into_iter().map(Event::BandLeaves));
        if camp.payday_passed {
            self.pay_everyone(&people, events);
        }
        if camp.drove && self.missing_for(TravelMode::Caravan).is_none() {
            self.change_travel_mode(TravelMode::Caravan);
        }
        events.extend(self.settle_animals());
    }

    /// Puts the party where the camp is. In the same place it stays where it
    /// stands.
    pub(super) fn stand_at(&mut self, there: &Standpoint) {
        if !self.away() && there.road().is_none() && self.party_at == there.at {
            return;
        }
        // The day's meeting on the road is not rolled for again.
        let rolled = (self.journey.and_then(|j| j.last_encounter_roll))
            .max(self.off_road.and_then(|off| off.last_encounter_roll));
        self.party_at = there.at;
        self.party_site = there.site;
        self.party_pos = there.pos;
        self.town_walk = None;
        self.journey = there.journey.map(|journey| Journey {
            last_encounter_roll: rolled.max(journey.last_encounter_roll),
            ..journey
        });
        self.off_road = there.off_road.map(|off| OffRoad {
            last_encounter_roll: rolled.max(off.last_encounter_roll),
            ..off
        });
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            person.at = there.at;
        }
    }

    /// How far the camp is by road from the place `to`.
    pub(crate) fn camp_road_to(&self, to: PlaceId) -> Option<Distance> {
        let camp = &self.standing_camp.as_ref()?.stands;
        let by = |end: PlaceId| -> Option<Distance> {
            if end == to {
                return Some(Distance::ZERO);
            }
            Some(self.shortest_route(end, to)?.length)
        };
        let way = match camp.road() {
            None => by(camp.at),
            Some(road) => {
                let back = by(road.from).map(|rest| rest + road.walked);
                let on = by(road.to).map(|rest| rest + road.left());
                back.into_iter().chain(on).min()
            }
        }?;
        Some(way + camp.off())
    }

    /// How long until the company would be here if the player sent for it
    /// now: a rider there, the pack-up, and the way back at its own pace.
    pub(super) fn camp_would_take(&self) -> Result<(GameMinutes, GameMinutes), CommandError> {
        let camp = self
            .standing_camp
            .as_ref()
            .ok_or(CommandError::NoCampStands)?;
        if camp.coming.is_some() {
            return Err(CommandError::CampOnItsWay);
        }
        if self.camp_heads() == 0 {
            return Err(CommandError::NobodyInCamp);
        }
        if self.camp_is_near().is_some() {
            return Err(CommandError::CampIsNear);
        }
        if self.away() {
            return Err(CommandError::NobodyToSend);
        }
        let to = self.party_at;
        let way = self.camp_road_to(to).ok_or(CommandError::NoRoad {
            from: camp.stands.at,
            to,
        })?;
        let pace = if camp.drove {
            TravelMode::Caravan
        } else {
            TravelMode::OnFoot
        };
        let word = TravelMode::Horse.time_for(Terrain::Road, way).minutes();
        let word = GameMinutes::new(word + PACK_UP_HOURS * MINUTES_PER_HOUR);
        Ok((word, pace.time_for(Terrain::Road, way)))
    }

    /// See [`Command::SendForCamp`].
    pub(crate) fn send_for_camp(&mut self) -> Result<Vec<Event>, CommandError> {
        let (word, road) = self.camp_would_take()?;
        let to = self.party_at;
        let sets_out = self.absolute_minute() + u64::from(word.minutes());
        let coming = Coming {
            to,
            sets_out,
            arrives: sets_out + u64::from(road.minutes()),
            spot: self.party_spot(),
        };
        if let Some(camp) = &mut self.standing_camp {
            camp.coming = Some(coming);
        }
        Ok(vec![Event::CampSentFor {
            to,
            time: GameMinutes::new(word.minutes() + road.minutes()),
        }])
    }

    /// Moves a company that was sent for along. Every move of the clock ends
    /// here.
    pub(crate) fn camp_tick(&mut self, events: &mut Vec<Event>) {
        let now = self.absolute_minute();
        let Some(camp) = &mut self.standing_camp else {
            return;
        };
        let Some(coming) = camp.coming.filter(|coming| now >= coming.sets_out) else {
            return;
        };
        if camp.pitched {
            camp.pitched = false;
            camp.layout = None;
            let spot = camp.spot;
            camp.spot = coming.spot;
            for wagon in &mut self.wagons {
                if wagon.stands == Some(spot) && wagon.gone_at.is_none() {
                    wagon.stands = Some(coming.spot);
                }
            }
        }
        if now < coming.arrives {
            return;
        }
        camp.coming = None;
        camp.stands = Standpoint::in_place(coming.to);
        events.push(Event::CampArrived { at: coming.to });
        let here = !self.away() && self.party_at == coming.to;
        if here && !self.camped && !self.is_held() && self.ride.is_none() {
            self.meet_camp(events);
        }
    }

    /// The day turned, and those in the camp have had their night: what they
    /// ate and burned, and what came of it.
    pub(crate) fn camp_day(&mut self) {
        let people = self.camp_people();
        let Some(mut camp) = self.standing_camp.take() else {
            return;
        };
        let count = self.camp_heads();
        if count > 0 {
            let food = camp.take(ItemType::Food, count);
            let water = camp.take(ItemType::Water, count);
            let fires = fires_with(count, self.apart_at_the_fire(&people));
            let wood = camp.take(ItemType::Wood, fires);
            let had = |items: &[Item]| items.iter().map(|item| item.count).sum();
            let shelter = if tents_for(count) == 0 {
                Portion::default()
            } else {
                Portion::of(camp.tents().saturating_mul(PEOPLE_PER_TENT), count)
            };
            let night = Night {
                food: Portion::of(had(&food), count),
                water: Portion::of(had(&water), count),
                wood: Portion::of(had(&wood), fires),
                shelter,
            };
            self.use_up(&food, &people);
            self.use_up(&water, &people);
            // Whatever the party is doing, they have a camp.
            let rough = std::mem::take(&mut self.rough_halt);
            self.restore_on_road(&people, shelter);
            self.penalize_missing_supplies(&people, night);
            self.rough_halt = rough;
            if night.wood.is_full() {
                for id in &people {
                    if let Some(sheet) = self.people[id.index()].sheet.as_mut() {
                        let most = sheet.max_resilience();
                        let better = sheet.resilience.saturating_add(CAMP_FIRE_RESILIENCE);
                        sheet.resilience = better.min(most).max(sheet.resilience);
                    }
                }
            }
            self.feel_night(&people, night, false);
            self.bands_feel_night(true, night, false);
        }
        self.standing_camp = Some(camp);
        self.camp_partings(&people);
    }

    /// Those in the camp who have had enough: they tell whoever is in charge,
    /// who talks them round for a while, and then they are gone.
    pub(super) fn camp_partings(&mut self, people: &[PersonId]) {
        let far = |off: OffRoad| crate::staying::is_far(off);
        let camp = self.standing_camp.as_ref();
        if camp.is_none_or(|camp| camp.stands.off_road.is_some_and(far)) {
            return;
        }
        let mut news = Vec::new();
        for &person in people {
            if let Some(cause) = self.goes_now(person) {
                self.walk_out(person, cause, &mut Vec::new());
                news.push(News {
                    person,
                    cause,
                    gone: true,
                });
                continue;
            }
            let warned = self.has_warned(person);
            let Some(cause) = self.why_leave(person).filter(|_| !warned) else {
                continue;
            };
            let on = self.date;
            self.set_warning(
                person,
                Warning {
                    cause,
                    on,
                    answer: Answer::Explain,
                    kept: false,
                },
            );
            news.push(News {
                person,
                cause: Some(cause),
                gone: false,
            });
        }
        let bands = self.band_partings(true);
        if let Some(camp) = &mut self.standing_camp {
            // Told of once for each band: what it came to.
            for new in bands {
                let old = camp.band_news.iter().position(|o| o.captain == new.captain);
                let before = old.map_or(0, |at| camp.band_news.remove(at).gone);
                camp.band_news.push(BandNews {
                    gone: before + new.gone,
                    ..new
                });
            }
            // Someone who has gone is told of once, not as warned first.
            let gone = |person| news.iter().any(|new| new.gone && new.person == person);
            camp.news.retain(|old| !gone(old.person));
            camp.news.extend(news);
        }
    }

    /// Payday came round with the purse away from the camp. The first one
    /// waits for the player; past that they count themselves unpaid.
    pub(crate) fn camp_payday(&mut self) {
        let people = self.camp_people();
        let Some(camp) = &mut self.standing_camp else {
            return;
        };
        if std::mem::replace(&mut camp.payday_passed, true) {
            for id in people {
                self.miss_wages(id);
            }
            self.camp_bands_miss_wages();
        }
    }

    /// A companion in the camp goes to the party, wherever it is.
    pub(crate) fn come_from_camp(&mut self, id: PersonId) {
        let (at, site) = (self.party_at, self.party_site);
        let person = &mut self.people[id.index()];
        if std::mem::take(&mut person.at_camp) {
            person.in_party = true;
            person.at = at;
            person.site = site;
        }
    }

    /// How long what the camp has lasts those in it.
    pub fn camp_stores(&self) -> Option<CampStores> {
        let camp = self.standing_camp.as_ref()?;
        let company = self.camp_people();
        let people = self.camp_heads();
        let fires = fires_with(people, self.apart_at_the_fire(&company));
        Some(CampStores {
            food_days: camp.holding(ItemType::Food) / people.max(1),
            water_days: camp.holding(ItemType::Water) / people.max(1),
            fire_nights: camp.holding(ItemType::Wood) / fires,
        })
    }

    /// The ground of the camp left standing, while it is pitched.
    pub fn camp_left_standing(&self) -> Option<&CampLayout> {
        let camp = self.standing_camp.as_ref().filter(|camp| camp.pitched)?;
        camp.layout.as_ref()
    }

    /// The next leg back to the camp, of at most `most`, along the roads.
    pub fn camp_leg(&self, most: GameMinutes) -> Result<CampLeg, CommandError> {
        let camp = self
            .standing_camp
            .as_ref()
            .ok_or(CommandError::NoCampStands)?;
        if self.camp_is_near().is_some() {
            return Ok(CampLeg::Join);
        }
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        // Sent for, it is met where it is bound.
        let stands = match camp.coming {
            Some(coming) => Standpoint::in_place(coming.to),
            None => camp.stands,
        };
        let order = |to: PlaceId, far: Distance| {
            let time = self.travel_mode.time_for(Terrain::Road, far).min(most);
            CampLeg::Order(Command::Travel { to, time })
        };
        // The ends of the camp's road, and how far it is on from each.
        let ends: Vec<(PlaceId, Distance)> = match stands.road() {
            None => vec![(stands.at, Distance::ZERO)],
            Some(road) => vec![(road.from, road.walked), (road.to, road.left())],
        };
        // From a place, the way there: how far, the first stop, and the whole
        // road to it unless the camp is on it.
        let from_place = |here: PlaceId| -> Option<(Distance, Option<(PlaceId, Distance)>)> {
            let ways = ends.iter().filter_map(|&(end, on)| {
                if end == here {
                    let far = stands.road().map(|road| {
                        let other = if road.from == here {
                            road.to
                        } else {
                            road.from
                        };
                        (other, on)
                    });
                    return Some((on, far));
                }
                let route = self.shortest_route(here, end)?;
                let first = *route.stops.iter().find(|&&stop| stop != here)?;
                let road = self.road_between(here, first)?;
                Some((route.length + on, Some((first, road.length))))
            });
            ways.min_by_key(|(far, _)| *far)
        };
        let nowhere = CommandError::NoRoad {
            from: self.party_at,
            to: stands.at,
        };
        if self.off_road.is_some() {
            let nearest = ends.iter().min_by_key(|(_, on)| *on).ok_or(nowhere)?;
            return Ok(CampLeg::Across(nearest.0));
        }
        if let Some(journey) = self.journey {
            if let Some(road) = stands.road() {
                let forward = match (road.from, road.to) {
                    ends if ends == (journey.from, journey.to) => Some(road.walked),
                    ends if ends == (journey.to, journey.from) => Some(road.left()),
                    _ => None,
                };
                if let Some(at) = forward {
                    return Ok(if at >= journey.walked {
                        order(journey.to, at - journey.walked)
                    } else {
                        order(journey.from, journey.walked - at)
                    });
                }
            }
            let on = from_place(journey.to).map(|(far, _)| (far + journey.left(), journey.to));
            let back =
                from_place(journey.from).map(|(far, _)| (far + journey.walked, journey.from));
            let (_, to) = on.into_iter().chain(back).min().ok_or(nowhere)?;
            let far = if to == journey.to {
                journey.left()
            } else {
                journey.walked
            };
            return Ok(order(to, far));
        }
        match from_place(self.party_at) {
            Some((_, Some((to, far)))) => Ok(order(to, far)),
            // It is here, or will be.
            Some((_, None)) => Err(CommandError::CampOnItsWay),
            None => Err(nowhere),
        }
    }
}
