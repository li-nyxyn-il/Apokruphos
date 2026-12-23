//! Taking and leaving places in a caravan ([`crate::caravan`]).

use super::*;
use crate::caravan::{Ride, RideOver, CARAVAN_WAITS_MINUTES};

impl World {
    /// Takes places for the whole party in the caravan that leaves today for
    /// `to`, for its fare or as its guards. Everything is checked before
    /// anything changes.
    pub(super) fn join_caravan(
        &mut self,
        to: &str,
        guard: bool,
    ) -> Result<Vec<Event>, CommandError> {
        if self.ride.is_some() {
            return Err(CommandError::InCaravan);
        }
        let offer = self
            .caravans_here()
            .into_iter()
            .find(|offer| self.place(offer.to).is_some_and(|place| place.key == to))
            .filter(|offer| offer.days == 0)
            .ok_or_else(|| CommandError::NoCaravan(to.to_string()))?;
        let people = self.party().count() as u32;
        let fares = if guard { 0 } else { people };
        let paid = offer.fare.saturating_mul(fares);
        if self.party_purse() < paid {
            return Err(CommandError::PriceTooHigh { copper: paid });
        }
        let (_, consumed) = self.party_pays(paid);
        // A wagon of the party's own stays in town.
        let left = match self.travel_mode {
            TravelMode::Caravan => self.change_travel_mode(TravelMode::OnFoot),
            _ => Vec::new(),
        };
        self.ride = Some(Ride {
            to: offer.to,
            fares,
            guard,
            before: self.travel_mode,
            waits_until: self.absolute_minute() + CARAVAN_WAITS_MINUTES,
        });
        self.travel_mode = TravelMode::Caravan;
        let mut events = vec![Event::CaravanJoined {
            to: offer.to,
            paid,
            guard,
        }];
        events.extend(consumed);
        events.extend(left);
        Ok(events)
    }

    /// The party gives up its places where it stands. The fare is not
    /// returned.
    pub(super) fn leave_caravan(&mut self) -> Result<Vec<Event>, CommandError> {
        match self.end_ride(RideOver::Left) {
            Some(event) => {
                let mut events = vec![event];
                events.extend(self.settle_animals());
                Ok(events)
            }
            None => Err(CommandError::NotInCaravan),
        }
    }

    /// Ends the party's ride, if it has one: it travels as it did before.
    pub(crate) fn end_ride(&mut self, why: RideOver) -> Option<Event> {
        let ride = self.ride.take()?;
        self.travel_mode = ride.before;
        Some(Event::CaravanLeft { to: ride.to, why })
    }

    /// The caravan goes on without a party that has stayed in a town longer
    /// than it waits.
    pub(super) fn miss_caravan(&mut self) -> Option<Event> {
        let ride = self.ride?;
        let in_town = self.journey.is_none() && self.off_road.is_none();
        if !in_town || self.absolute_minute() < ride.waits_until {
            return None;
        }
        self.end_ride(RideOver::WentOn)
    }

    /// Keeps the caravan waiting a day from now: it has just come to a town,
    /// or is about to set out of one with the party.
    pub(super) fn hold_caravan(&mut self) {
        let until = self.absolute_minute() + CARAVAN_WAITS_MINUTES;
        if let Some(ride) = &mut self.ride {
            ride.waits_until = until;
        }
    }

    /// True when others fight for the party: it paid for its places, and
    /// the caravan has guards.
    pub(super) fn guarded_by_caravan(&self) -> bool {
        self.ride.is_some_and(|ride| !ride.guard)
    }
}
