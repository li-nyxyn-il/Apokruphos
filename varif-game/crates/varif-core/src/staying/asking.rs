//! Companions who ask to speak, how they are answered, and the lines and pages about who stays.

use super::*;

impl World {
    /// The next person with something to say asks to speak with the player:
    /// a follower who has not warned them yet, or else someone who would come
    /// back.
    pub(crate) fn someone_asks(&mut self, events: &mut Vec<Event>) {
        self.asking = None;
        if self.fight.is_some() || self.is_held() {
            return;
        }
        let warns = self.followers_now().into_iter().find_map(|person| {
            // Someone who goes without a word tonight has none to say.
            let silent = self.has_warned(person) || self.people[person.index()].leaving;
            let cause = self.why_leave(person).filter(|_| !silent)?;
            Some(Asking {
                person,
                cause,
                back: false,
            })
        });
        let back = || self.would_come_back().filter(|_| self.can_part());
        self.asking = warns.or_else(back);
        if let Some(Asking {
            person,
            cause,
            back,
        }) = self.asking
        {
            events.push(Event::AsksToSpeak {
                person,
                cause,
                back,
            });
        }
    }

    /// Who waits for the player's answer, if someone still does.
    pub fn who_asks(&self) -> Option<Asking> {
        let asking = self.asking?;
        let person = self.person(asking.person)?;
        let waits = !person.dead
            && person.in_party != asking.back
            && person.captive.is_none()
            && person.sold.is_none();
        (waits && self.fight.is_none() && !self.is_held()).then_some(asking)
    }

    /// See [`Command::AnswerCompanion`].
    pub(crate) fn answer_companion(&mut self, answer: Answer) -> Result<Vec<Event>, CommandError> {
        let asking = self.who_asks().ok_or(CommandError::NobodyAsks)?;
        let id = asking.person;
        if !answers_to(asking).contains(&answer) {
            return Err(CommandError::NobodyAsks);
        }
        let today = self.date;
        self.spend_evening();
        let mut events = vec![Event::CompanionAnswered { person: id, answer }];
        match answer {
            Answer::LetGo => events.extend(self.dismiss(id)?),
            Answer::TurnAway => self.has_asked(id),
            Answer::TakeBack => self.take_back(id, &mut events)?,
            Answer::Pay if !self.pay_wages(id, &mut events) => {
                return Err(CommandError::CannotAfford);
            }
            Answer::Promise | Answer::Explain | Answer::Pay => self.set_warning(
                id,
                Warning {
                    cause: asking.cause,
                    on: today,
                    answer,
                    kept: false,
                },
            ),
        }
        self.someone_asks(&mut events);
        Ok(events)
    }

    /// Whether `id` has said they have had enough.
    pub(crate) fn has_warned(&self, id: PersonId) -> bool {
        let service = self.people[id.index()].service.as_ref();
        service.is_some_and(|service| service.warning.is_some())
    }

    /// `id` has had their answer. An explanation settles what is done.
    pub(crate) fn set_warning(&mut self, id: PersonId, warning: Warning) {
        let tales = self.tales.len();
        let service = self.service_of(id);
        if warning.answer == Answer::Explain {
            service.tales_from = tales;
            service.quiet_from = warning.on;
            service.defeats = 0;
        }
        service.warning = Some(warning);
    }

    pub(super) fn has_asked(&mut self, id: PersonId) {
        if let Some(left) = &mut self.people[id.index()].left {
            left.asked = true;
        }
    }

    /// `id` has found the company again, and is taken back with what they
    /// were owed.
    pub(super) fn take_back(
        &mut self,
        id: PersonId,
        events: &mut Vec<Event>,
    ) -> Result<(), CommandError> {
        let owed = self.people[id.index()].left.map_or(0, |left| left.owed);
        if self.party_purse() < owed {
            return Err(CommandError::CannotAfford);
        }
        events.extend(self.join_from_afar(id)?);
        events.extend(self.party_pays(owed).1);
        let sheet = self.people[id.index()].sheet.as_ref();
        let attitude = sheet.and_then(|sheet| sheet.role.attitude());
        let short = MENDED_REGARD.saturating_sub(attitude.unwrap_or(MENDED_REGARD));
        events.extend(self.regard(id, i64::from(short)));
        self.has_asked(id);
        Ok(())
    }

    /// What the screen shows while someone waits for the player's answer.
    pub fn asking_page(&self) -> Option<CaptivePage> {
        let asking = self.who_asks()?;
        let name = person_name(self, asking.person);
        let person = self.person(asking.person)?;
        let owed = if asking.back {
            person.left.map_or(0, |left| left.owed)
        } else {
            self.wages_owed(asking.person)
        };
        let short = self.party_purse() < owed;
        let title = if asking.back {
            format!("{name} has come back")
        } else {
            format!("{name} asks to speak with you")
        };
        let mut lines = vec![if asking.back {
            back_words(asking.cause).to_string()
        } else {
            asking.cause.words().to_string()
        }];
        if owed > 0 {
            lines.push(format!("You owe them {}.", coins_text(owed)));
        }
        let choices = answers_to(asking)
            .iter()
            .map(|&answer| {
                let pays = answer == Answer::Pay || (answer == Answer::TakeBack && owed > 0);
                let label = match answer {
                    Answer::Promise => "Promise it will change".to_string(),
                    Answer::Explain => "Tell them why".to_string(),
                    Answer::Pay => format!("Pay them ({})", coins_text(owed)),
                    Answer::LetGo => "Let them go".to_string(),
                    Answer::TakeBack if pays => {
                        format!("Pay them and take them back ({})", coins_text(owed))
                    }
                    Answer::TakeBack => "Take them back".to_string(),
                    Answer::TurnAway => "Send them away".to_string(),
                };
                CaptiveOption {
                    label,
                    command: Command::AnswerCompanion(answer),
                    why_not: (pays && short).then(|| "The party does not have that.".to_string()),
                }
            })
            .collect();
        Some(CaptivePage {
            title,
            lines,
            choices,
        })
    }

    /// How the company is and what it is owed, for its page.
    pub(crate) fn staying_lines(&self) -> Vec<String> {
        let company = self.followers_now();
        let mut lines: Vec<String> = company
            .iter()
            .take(TOLD_APART)
            .map(|id| self.staying_line(*id))
            .collect();
        let rest = company.get(TOLD_APART..).unwrap_or_default();
        if !rest.is_empty() {
            let low = rest.iter().filter_map(|id| self.spirits(*id));
            let low = low.filter(|spirits| *spirits < LOW_SPIRITS).count();
            lines.push(format!(
                "And {} more, {low} of them in wretched spirits.",
                rest.len()
            ));
        }
        let wages = self.wages();
        if wages > 0 {
            lines.push(format!(
                "Wages of {} a week, paid on {PAYDAY}.",
                coins_text(wages)
            ));
        }
        lines
    }

    pub(super) fn staying_line(&self, id: PersonId) -> String {
        let person = &self.people[id.index()];
        let spirits = spirits_word(self.spirits(id).unwrap_or(FIRST_SPIRITS));
        let here = match &person.follows_for {
            None => String::new(),
            Some(Reason::Bond) => ", here for your sake".to_string(),
            Some(Reason::Renown) => ", here for your name".to_string(),
            Some(Reason::Wage) => ", here for a wage".to_string(),
            Some(Reason::OwnRoad { to }) => match self.find_place(to) {
                Some(to) => format!(", bound for {}", self.place_name(to)),
                None => ", on a road of their own".to_string(),
            },
            Some(Reason::FarRoad { to: Some(to) }) => format!(", bound for {to}"),
            Some(Reason::FarRoad { to: None }) => ", on a road of their own".to_string(),
        };
        let warned = if self.has_warned(id) {
            " They have warned you."
        } else {
            ""
        };
        format!("{}{here}: {spirits} spirits.{warned}", person.name)
    }
}
