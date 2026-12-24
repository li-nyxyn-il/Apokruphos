//! A lesson in a tongue: an evening in camp or a day at a nedia.

use super::*;
use crate::character::Tongue;
use crate::tongues::{
    Teacher, EVENING_HOURS, EVENING_TEACHES, FLUENT, NEDIA_HOURS, NEDIA_TEACHES, STUDY_MIN_FATIGUE,
};

impl World {
    /// The player studies `tongue` for as long as the lesson takes. One
    /// lesson a day.
    pub(super) fn study(&mut self, tongue: Tongue) -> Result<Vec<Event>, CommandError> {
        let on = self.date;
        let player = self
            .player_id()
            .ok_or(CommandError::NobodyTeaches(tongue))?;
        let sheet = self.people[player.index()]
            .sheet
            .as_ref()
            .ok_or(CommandError::NobodyTeaches(tongue))?;
        if sheet.studied_on == Some(on) {
            return Err(CommandError::AlreadyStudied);
        }
        if sheet.tongue_level(tongue) >= FLUENT {
            return Err(CommandError::NothingToLearn(tongue));
        }
        let fatigue = sheet.fatigue;
        if self.has_evening() && self.evening_is_spent() {
            return Err(CommandError::EveningSpent);
        }
        let lesson = self
            .lessons()
            .into_iter()
            .find(|lesson| lesson.tongue == tongue)
            .ok_or(CommandError::NobodyTeaches(tongue))?;
        let (teacher, hours, taught) = match lesson.teacher {
            Teacher::Companion(_) if fatigue < STUDY_MIN_FATIGUE => {
                return Err(CommandError::TooTiredToStudy)
            }
            Teacher::Companion(id) => (Some(id), EVENING_HOURS, EVENING_TEACHES),
            Teacher::Nedia => (None, NEDIA_HOURS, NEDIA_TEACHES),
        };
        if teacher.is_some() {
            self.spend_evening();
        }
        if let Some(sheet) = self.people[player.index()].sheet.as_mut() {
            sheet.studied_on = Some(on);
        }
        let mut events = vec![Event::Studied {
            person: player,
            tongue,
            teacher,
            hours,
        }];
        let taught = self.study_teaches(taught);
        events.extend(self.teach(player, tongue, taught));
        let moved = self.advance(hours_as_minutes(hours), AdvanceKind::Spend);
        events.extend(moved.events);
        Ok(events)
    }
}
