//! The pages that show a standing camp: leaving it and being away from it.

use super::*;

impl World {
    /// Where the camp stands, in words.
    pub(super) fn camp_place_text(&self, camp: &StandingCamp) -> String {
        match camp.stands.road() {
            Some(road) => format!(
                "on the road from {} to {}",
                self.place_name(road.from),
                self.place_name(road.to)
            ),
            None => format!("at {}", self.place_name(camp.stands.at)),
        }
    }

    pub(super) fn names_text(&self, people: &[PersonId]) -> String {
        /// How many are told by name.
        const NAMED: usize = 6;
        let mut names: Vec<String> = people
            .iter()
            .take(NAMED)
            .map(|id| person_name(self, *id).to_string())
            .collect();
        match people.len().saturating_sub(NAMED) {
            0 => {}
            more => names.push(format!("{more} more")),
        }
        list_text(&names.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// What the screen shows of the camp: leaving it standing, while the party
    /// is in it, and how it does without them, while they are away. `None`
    /// with neither.
    pub fn camp_page(&self) -> Option<CaptivePage> {
        match &self.standing_camp {
            Some(camp) => Some(self.away_page(camp)),
            None => self.may_leave_camp().ok().map(|()| self.leaving_page()),
        }
    }

    pub(super) fn leaving_page(&self) -> CaptivePage {
        let staying = self.would_stay();
        let mut going = self.going();
        going.retain(|id| Some(*id) != self.player_id());
        let mut lines = vec![
            "You can go on without packing up. The tents, the wagons and the spare animals \
             stay, and the camp waits for you."
                .to_string(),
            crate::company::going_line(self, &going),
        ];
        let minder = self.who_minds_camp();
        match minder {
            Some(minder) => {
                lines.push(format!("Staying: {}.", self.names_text(&staying)));
                lines.push(format!("{} is in charge.", person_name(self, minder)));
            }
            None if self.banded(false) > 0 => {}
            None => lines.push("Nobody would stay in it.".to_string()),
        }
        let banded = self.banded(false);
        let stay = staying.len() as u32 + banded;
        let go = self.mouths() - stay;
        if banded > 0 {
            lines.push(format!("The {banded} you have hired stay with it."));
        }
        let food = self.party_holding(ItemType::Food);
        let mut choices: Vec<CaptiveOption> = Split::ALL
            .into_iter()
            .take(if stay == 0 { 1 } else { 3 })
            .map(|split| {
                let kept = split.kept(food, stay, go);
                let days = |food: u32, people: u32| match food / people.max(1) {
                    1 => "1 day".to_string(),
                    days => format!("{days} days"),
                };
                let words = match split {
                    _ if stay == 0 => "Leave it standing",
                    Split::ByHeads => "Leave it, sharing the stores evenly",
                    Split::MoreForCamp => "Leave it with more of the stores",
                    Split::MoreForRoad => "Leave it with less of the stores",
                };
                let label = if stay == 0 {
                    words.to_string()
                } else {
                    format!(
                        "{words} (food for {} there, {} with you)",
                        days(kept, stay),
                        days(food - kept, go)
                    )
                };
                CaptiveOption {
                    label,
                    command: Command::LeaveCamp { split },
                    why_not: None,
                }
            })
            .collect();
        let others = staying.into_iter().filter(|id| Some(*id) != minder);
        choices.extend(others.map(|person| CaptiveOption {
            label: format!("Put {} in charge", person_name(self, person)),
            command: Command::PutInCharge { person },
            why_not: None,
        }));
        CaptivePage {
            title: "Leave the camp standing".to_string(),
            lines,
            choices,
        }
    }

    pub(super) fn away_page(&self, camp: &StandingCamp) -> CaptivePage {
        let people = self.camp_people();
        let now = self.absolute_minute();
        let place = self.camp_place_text(camp);
        let mut lines = vec![match camp.coming {
            Some(coming) if now >= coming.sets_out => {
                format!(
                    "Your company is on its way to {}.",
                    self.place_name(coming.to)
                )
            }
            _ if camp.pitched => format!("Your camp stands {place}."),
            _ => format!("Your company waits for you {place}."),
        }];
        if let Some(coming) = camp.coming {
            let left = GameMinutes::new(coming.arrives.saturating_sub(now) as u32);
            lines.push(format!(
                "You have sent for it. It will be at {} in {left}.",
                self.place_name(coming.to)
            ));
        }
        match self.who_minds_camp() {
            Some(minder) => {
                let with = self.names_text(&people);
                let minder = person_name(self, minder);
                lines.push(format!("In it: {with}. {minder} is in charge."));
            }
            None if self.banded(true) > 0 => {}
            None => lines.push("Nobody is in it.".to_string()),
        }
        if self.banded(true) > 0 {
            lines.push(format!("{} hired people are in it.", self.banded(true)));
        }
        if let Some(stores) = self.camp_stores().filter(|_| self.camp_heads() > 0) {
            let counted = |count: u32, thing: &str| match count {
                1 => format!("1 {thing}"),
                _ => format!("{count} {thing}s"),
            };
            lines.push(format!(
                "You left them enough food for {} more, water for {} and wood for {}.",
                counted(stores.food_days, "day"),
                counted(stores.water_days, "day"),
                counted(stores.fire_nights, "night"),
            ));
        }
        let near = self.camp_is_near();
        let join = CaptiveOption {
            label: match near {
                Some(walk) if !walk.is_zero() => format!("Go back to it ({walk})"),
                _ => "Go back to it".to_string(),
            },
            command: Command::JoinCamp,
            why_not: if near.is_none() {
                Some(CommandError::CampNotNear.to_string())
            } else if self.camped {
                Some(CommandError::StillCamped.to_string())
            } else {
                None
            },
        };
        let (label, why_not) = match self.camp_would_take() {
            Ok((word, road)) => {
                let time = GameMinutes::new(word.minutes() + road.minutes());
                (format!("Send word for them to come here ({time})"), None)
            }
            Err(error) => (
                "Send word for them to come here".to_string(),
                Some(error.to_string()),
            ),
        };
        let send = CaptiveOption {
            label,
            command: Command::SendForCamp,
            why_not,
        };
        CaptivePage {
            title: "Your camp".to_string(),
            lines,
            choices: vec![join, send],
        }
    }
}
