//! Setting where a person spends each part of the day.

use super::*;

impl World {
    pub(super) fn set_schedule(
        &mut self,
        id: PersonId,
        schedule: Schedule,
    ) -> Result<Vec<Event>, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if person.is_player() {
            return Err(CommandError::NotAnNpc);
        }
        for span in &schedule.spans {
            if span.hours == 0 {
                return Err(CommandError::EmptySpan);
            }
            let place = self
                .place(span.whereabouts.place)
                .ok_or(CommandError::UnknownPlace(span.whereabouts.place))?;
            if let Some(site) = span.whereabouts.site {
                if place.site(site).is_none() {
                    return Err(CommandError::UnknownSite(site));
                }
            }
            if let Some(road) = span.whereabouts.on_the_road {
                if self.place(road.from).is_none() {
                    return Err(CommandError::UnknownPlace(road.from));
                }
                if self.place(road.to).is_none() {
                    return Err(CommandError::UnknownPlace(road.to));
                }
                if self.road_between(road.from, road.to).is_none() {
                    return Err(CommandError::NoRoadForLeg {
                        from: road.from,
                        to: road.to,
                    });
                }
                if span.whereabouts.place != road.to {
                    return Err(CommandError::LegNotToPlace);
                }
                if span.whereabouts.site.is_some() {
                    return Err(CommandError::SiteOnTheRoad);
                }
            }
        }
        self.people[id.index()].schedule = schedule;
        // They are wherever the new schedule says, so a walk under the old
        // one ends.
        self.npc_walks.remove(&id);
        Ok(vec![Event::ScheduleChanged { person: id }])
    }
}
