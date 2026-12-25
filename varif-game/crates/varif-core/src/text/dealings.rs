//! The event lines for dealings with others: talk, quests, trade, captivity and the body.

use super::*;

/// The line for talk, gifts, fights, factions and crimes.
pub(super) fn talk_line(world: &World, event: &Event) -> String {
    match event {
        Event::ConversationOpened { person, .. } if !world.understanding(*person).can_talk() => {
            format!("You greet {}.", person_name(world, *person))
        }
        Event::ConversationOpened {
            person, standing, ..
        } => format!(
            "You speak with {} (friendliness {}).",
            person_name(world, *person),
            standing.friendliness
        ),
        Event::FlagSet { flag } => format!("Flag set: {flag}."),
        Event::FlagCleared { flag } => format!("Flag cleared: {flag}."),
        Event::ItemGiven {
            person,
            item,
            count,
        } => format!("{} gives you {count} {item}.", person_name(world, *person)),
        Event::ItemTaken {
            person,
            item,
            count,
        } => format!("You give {} {count} {item}.", person_name(world, *person)),
        Event::CoinsPaid { person, copper } => {
            format!(
                "You pay {} {}.",
                person_name(world, *person),
                coins_text(*copper)
            )
        }
        Event::ItemGranted { item, count } => format!("You receive {count} {item}."),
        Event::LitanyTaught { person } => format!(
            "{} teaches you the litany: “{}”",
            person_name(world, *person),
            crate::rites::litany().litany
        ),
        Event::CombatStarted { person } => format!("{} attacks.", person_name(world, *person)),
        Event::FightBegan { cause, .. } => match cause {
            FightCause::TooHostileToTalk { person }
            | FightCause::Dialogue { person }
            | FightCause::Robbers { person }
            | FightCause::PlayerAttack { person } => {
                let begins = format!("A fight with {} begins.", person_name(world, *person));
                match world.kill_warning() {
                    Some(warning) => format!("{begins} {warning}"),
                    None => begins,
                }
            }
            FightCause::Hunt { mob } => format!("The party closes on the {}.", mob.name()),
            FightCause::Encounter { mob } => format!("The {} come at the party.", mob.name()),
            FightCause::Haunt { mob } => {
                format!(
                    "The {} that haunts you comes back in the night.",
                    mob.name()
                )
            }
        },
        Event::FightRound {
            round,
            events,
            reasons,
        } => {
            let (mut hits, mut misses, mut downed, mut yielded) = (0, 0, 0, 0);
            let running = reasons.values().filter(|r| **r == ReasonTag::Flee).count();
            for event in events {
                match event {
                    CombatEvent::AttackResolved { hit: true, .. } => hits += 1,
                    CombatEvent::AttackResolved { hit: false, .. }
                    | CombatEvent::StrikeWhiffed { .. } => misses += 1,
                    CombatEvent::Downed { .. } => downed += 1,
                    CombatEvent::Yielded { .. } => yielded += 1,
                    _ => {}
                }
            }
            let mut line = format!("Round {round}: {hits} hits, {misses} misses, {downed} down.");
            if running > 0 {
                line.push_str(&format!(" {running} running for it."));
            }
            if yielded > 0 {
                line.push_str(&format!(" {yielded} gave up."));
            }
            line
        }
        Event::FightEnded { outcome, .. } => match outcome {
            FightOutcome::Won(side) if *side == Side::PARTY => {
                "The party wins the fight.".to_string()
            }
            FightOutcome::Won(_) => "The party loses the fight.".to_string(),
            FightOutcome::NobodyStanding => "Nobody is left standing.".to_string(),
        },
        Event::RecruitableChanged {
            person,
            recruitable,
        } => {
            if *recruitable {
                format!("{} could now join the party.", person_name(world, *person))
            } else {
                format!("{} will not join the party.", person_name(world, *person))
            }
        }
        Event::Said {
            person,
            text,
            reply,
        } => {
            if reply.trim().is_empty() {
                format!(
                    "You: \"{text}\"
{} says nothing.",
                    person_name(world, *person)
                )
            } else {
                format!(
                    "You: \"{text}\"
{}: \"{reply}\"",
                    person_name(world, *person)
                )
            }
        }
        Event::ConversationEnded { person } => {
            format!("You leave {}.", person_name(world, *person))
        }
        Event::TooHostileToTalk {
            person,
            friendliness,
        } => format!(
            "{} is too hostile to talk to (friendliness {friendliness}). A fight begins.",
            person_name(world, *person)
        ),
        Event::HostilityChanged {
            from,
            toward,
            index,
        } => format!(
            "The {}'s hostility toward {} is now {index}.",
            world.faction_name(from),
            world.faction_name(toward)
        ),
        Event::FactionHeadChanged { faction, head } => match head {
            Some(person) => format!(
                "{} now leads the {}.",
                person_name(world, *person),
                world.faction_name(faction)
            ),
            None => format!("The {} no longer has a head.", world.faction_name(faction)),
        },
        Event::RoleAssigned {
            faction,
            role,
            person,
        } => format!(
            "{} is now {} of the {}.",
            person_name(world, *person),
            role_name(world, faction, role),
            world.faction_name(faction)
        ),
        Event::RoleRemoved {
            faction,
            role,
            person,
        } => format!(
            "{} is no longer {} of the {}.",
            person_name(world, *person),
            role_name(world, faction, role),
            world.faction_name(faction)
        ),
        Event::FactionActiveChanged { faction, active } => {
            if *active {
                format!("The {} comes into play.", world.faction_name(faction))
            } else {
                format!("The {} fades from play.", world.faction_name(faction))
            }
        }
        Event::CrimeRecorded {
            faction,
            victim: Some(victim),
            kind,
            ..
        } if kind == LOST_COMPANION => format!(
            "The {} holds the death of {} against you.",
            world.faction_name(faction),
            person_name(world, *victim)
        ),
        Event::CrimeRecorded {
            faction,
            offender,
            kind,
            weight,
            ..
        } => format!(
            "The {} records a crime of {kind} by {} (weight {weight}).",
            world.faction_name(faction),
            person_name(world, *offender)
        ),
        _ => unreachable!("talk_line is only called for its own events"),
    }
}

/// The line for quests, faction membership, animals, caravans and trade.
pub(super) fn quest_and_trade_line(world: &World, event: &Event) -> String {
    match event {
        Event::QuestStarted { quest, .. } => {
            format!("New quest: {}.", quest_name(world, quest))
        }
        Event::QuestStageChanged { quest, to, .. } => {
            let text = world
                .quest(quest)
                .and_then(|q| q.stage(to))
                .map(|s| s.objective.trim())
                .unwrap_or("");
            if text.is_empty() {
                format!("{}: the quest moves on.", quest_name(world, quest))
            } else {
                format!("{}: {text}", quest_name(world, quest))
            }
        }
        Event::ObjectiveDone {
            quest, objective, ..
        } => {
            let text = world
                .quest(quest)
                .and_then(|q| {
                    q.stages
                        .iter()
                        .flat_map(|s| &s.objectives)
                        .find(|o| &o.key == objective)
                })
                .map_or(objective.as_str(), |o| o.text.as_str());
            format!("{}: done, {text}.", quest_name(world, quest))
        }
        Event::QuestEnded { quest, outcome, .. } => {
            format!("Quest {}: {}.", outcome.name(), quest_name(world, quest))
        }
        Event::QuestRevealed { quest } => {
            format!("New quest: {}.", quest_name(world, quest))
        }
        Event::QuestSignal { .. } | Event::TopicAdded { .. } | Event::TopicRemoved { .. } => {
            String::new()
        }
        Event::QuestLoopStopped => {
            "The quests kept setting each other off, so the check stopped.".to_string()
        }
        Event::JoinedFaction { faction, role } => match role {
            Some(role) => format!(
                "You join the {} as {}.",
                world.faction_name(faction),
                role_name(world, faction, role)
            ),
            None => format!("You join the {}.", world.faction_name(faction)),
        },
        Event::LeftFaction { faction } => {
            format!("You leave the {}.", world.faction_name(faction))
        }
        Event::FactionFormed { faction } => {
            format!("You found the {}.", world.faction_name(faction))
        }
        Event::FatesDue { fighters } => format!(
            "The fight is won. {} fallen wait for your choice: fate kill, rob, capture or leave.",
            fighters.len()
        ),
        Event::AnimalBought { name, mob, owner } => format!(
            "The {} is called {name}, and is {}'s.",
            mob.name().to_lowercase(),
            person_name(world, *owner)
        ),
        Event::TurnedLoose { name, mob } => {
            format!(
                "The party lets {name} the {} go.",
                mob.name().to_lowercase()
            )
        }
        Event::PulleyPaid { copper } => format!(
            "The party's goods ride the pulley, for {}.",
            coins_text(*copper)
        ),
        Event::WagonLeft { on_the_road: false } => "The wagon is left standing here.".to_string(),
        Event::WagonLeft { on_the_road: true } => format!(
            "The wagon is left standing on the road. It will be there for {} days.",
            crate::WAGON_STANDS_MINUTES / (24 * 60)
        ),
        Event::WagonLost => {
            "  The wagon left on the road is gone, and all that was in it.".to_string()
        }
        Event::CaravanJoined { to, paid, guard } => {
            let place = world.place_name(*to);
            match guard {
                true => format!("The party will guard the caravan to {place}. It is ready to go."),
                false => format!(
                    "The party pays {} to ride with the caravan to {place}. It is ready to go.",
                    coins_text(*paid)
                ),
            }
        }
        Event::CaravanLeft { to, why } => {
            let place = world.place_name(*to);
            match why {
                crate::RideOver::Arrived => format!("The caravan ends its road at {place}."),
                crate::RideOver::Left => format!("The party leaves the caravan to {place}."),
                crate::RideOver::WentOn => {
                    format!("The caravan to {place} has gone on without the party.")
                }
            }
        }
        Event::CaravanDefended { mob, count } => format!(
            "  The caravan's guards drive off {}.",
            match count {
                1 => format!("the {}", mob.name()),
                _ => format!("{count} {}", mob.name()),
            }
        ),
        Event::WaresShown { person } => {
            format!("{} shows you what they have.", person_name(world, *person))
        }
        Event::StallShut { person, why } => {
            format!("{} is not trading: {why}.", person_name(world, *person))
        }
        Event::Traded {
            person,
            bought,
            sold,
            paid,
            earned,
        } => {
            let goods = |side: &[(String, u32)]| -> String {
                let lines: Vec<String> = side
                    .iter()
                    .map(|(key, count)| {
                        // One animal of the party's own goes by its name.
                        if let Some((_, name)) = key.split_once('/') {
                            return name.to_string();
                        }
                        let label = crate::trade_book()
                            .good(key)
                            .map_or(key.as_str(), |good| good.label.as_str());
                        format!("{} ×{count}", label.to_lowercase())
                    })
                    .collect();
                lines.join(", ")
            };
            let who = person_name(world, *person);
            let deal = match (bought.is_empty(), sold.is_empty()) {
                (false, true) => format!("You buy from {who}: {}.", goods(bought)),
                (true, _) => format!("You sell to {who}: {}.", goods(sold)),
                (false, false) => format!(
                    "You trade with {who}: {} for {}.",
                    goods(sold),
                    goods(bought)
                ),
            };
            let coins = match (paid, earned) {
                (0, 0) => "No coins change hands.".to_string(),
                (0, earned) => format!("You are paid {}.", coins_text(*earned)),
                (paid, _) => format!("You pay {}.", coins_text(*paid)),
            };
            format!("{deal} {coins}")
        }
        _ => unreachable!("quest_and_trade_line is only called for its own events"),
    }
}

/// The line for robbery, captivity, companions, wages, camps and hired bands.
pub(super) fn held_and_hired_line(world: &World, event: &Event) -> String {
    match event {
        Event::Robbed {
            person,
            copper,
            goods,
            horses,
            ..
        } => {
            let mut lost = vec![coins_text(*copper)];
            lost.extend(goods.iter().map(|(name, count)| format!("{name} ×{count}")));
            lost.extend(horses.iter().map(|name| format!("the horse {name}")));
            let lost = lost.join(", ");
            format!("{} is robbed of {lost}.", person_name(world, *person))
        }
        Event::Captured { person, .. } => {
            format!("{} is taken captive.", person_name(world, *person))
        }
        Event::Held { by, .. } => match by {
            Some(by) => format!("{} holds you captive.", person_name(world, *by)),
            None => "You are held captive.".to_string(),
        },
        Event::RansomSent { to, copper, time } => format!(
            "Word goes to {} for {}. It will be {time} there and back.",
            world.lender_name(to),
            coins_text(*copper)
        ),
        Event::EscapeFailed { person } => format!(
            "{} tries to get away, and is caught and hurt.",
            person_name(world, *person)
        ),
        Event::Freed { how } => world.freed_line(how),
        Event::StoppedByGuards { by, .. } => {
            format!("{} stops you at the gate.", person_name(world, *by))
        }
        Event::StoppedByRobbers { by, count, .. } => {
            let by = person_name(world, *by);
            match count {
                0 | 1 => format!("{by}, a robber, stops you on the road."),
                _ => format!("{by} and {} other robbers stop you on the road.", count - 1),
            }
        }
        Event::Dead { person, deed } => crate::burial::deed_line(world, *person, *deed),
        // PLACEHOLDER words.
        Event::Sold { person, to, copper } => format!(
            "{} gives you {} and leads {} away.",
            person_name(world, *to),
            coins_text(*copper),
            person_name(world, *person)
        ),
        Event::BoughtBack {
            person,
            from,
            copper,
        } => format!(
            "You give {} {}. {} walks free, and does not thank you.",
            person_name(world, *from),
            coins_text(*copper),
            person_name(world, *person)
        ),
        Event::Forgot { person } => format!(
            "{} wakes and looks round the camp as if for the first time.",
            person_name(world, *person)
        ),
        Event::WentOnAlone { person } => {
            format!("{} has gone on alone.", person_name(world, *person))
        }
        Event::DoneAtNight { says } => says.clone(),
        Event::WalkedOut { person, cause } => format!(
            "{} is gone in the morning. {}",
            person_name(world, *person),
            match cause {
                None => "They would not walk with someone who sells people.",
                Some(cause) => cause.gone_words(),
            }
        ),
        Event::AsksToSpeak { person, back, .. } => {
            let name = person_name(world, *person);
            if *back {
                format!("{name} has found you again, and wants a word.")
            } else {
                format!("{name} asks to speak with you.")
            }
        }
        Event::CompanionAnswered { person, answer } => {
            let name = person_name(world, *person);
            match answer {
                Answer::Promise => format!("{name} will hold you to that."),
                Answer::Explain => format!("{name} hears you out, and stays for now."),
                Answer::Pay => format!("{name} is paid, and stays."),
                Answer::LetGo => format!("{name} thanks you, and goes."),
                Answer::TakeBack => format!("{name} is with you again."),
                Answer::TurnAway => format!("{name} goes back the way they came."),
            }
        }
        Event::WagesPaid { people, copper } => {
            let whom = match people {
                1 => "one of the company".to_string(),
                many => format!("{many} of the company"),
            };
            format!("Payday. {} to {whom}.", coins_text(*copper))
        }
        Event::WagesMissed { people, copper } => {
            let whom = match people {
                1 => "One of the company is".to_string(),
                many => format!("{many} of the company are"),
            };
            format!(
                "Payday, and no coin for it. {whom} owed {}.",
                coins_text(*copper)
            )
        }
        Event::CampLeft { people, minder } => match (people, minder) {
            (0, _) | (_, None) => "You leave the camp standing, with nobody in it.".to_string(),
            (_, Some(minder)) => format!(
                "You leave the camp standing. {} minds it.",
                person_name(world, *minder)
            ),
        },
        Event::CampJoined { pitched, .. } => {
            if *pitched {
                "You are back in your camp.".to_string()
            } else {
                "Your company is with you again.".to_string()
            }
        }
        Event::CampSentFor { to, time } => format!(
            "Word goes to the camp. They will be at {} in {time}.",
            world.place_name(*to)
        ),
        Event::CampArrived { at } => {
            format!("Your company has come to {}.", world.place_name(*at))
        }
        Event::Hired {
            captain,
            hands,
            fighters,
        } => format!(
            "{} will answer to {}.",
            crate::bands::hired_words(*hands, *fighters),
            person_name(world, *captain)
        ),
        Event::BandLetGo { captain, people } => match people {
            1 => format!(
                "You let the one hired under {} go.",
                person_name(world, *captain)
            ),
            many => format!(
                "You let the {many} hired under {} go.",
                person_name(world, *captain)
            ),
        },
        Event::BandHandedOver { to, people } => match people {
            1 => format!(
                "The one who was hired answers to {} now.",
                person_name(world, *to)
            ),
            many => format!(
                "The {many} who were hired answer to {} now.",
                person_name(world, *to)
            ),
        },
        Event::BandLeaves(news) => news.line(world),
        Event::PutInCharge { person } => {
            format!("{} will mind the camp.", person_name(world, *person))
        }
        Event::WarnedAtCamp { person, .. } => format!(
            "{} has had enough, and has said so. They stay for now.",
            person_name(world, *person)
        ),
        Event::QuestReopened { quest, known } => match world.quest(quest).filter(|_| *known) {
            Some(quest) => format!("{} goes on.", quest.name),
            None => String::new(),
        },
        Event::CaptiveGone { person, how } => crate::captives::gone_line(world, *person, *how),
        Event::RobbersPaid { by, copper } => format!(
            "You pay {} {}, and they let you by.",
            person_name(world, *by),
            coins_text(*copper)
        ),
        Event::BloodPricePaid { copper } => {
            format!("You pay the blood price: {}.", coins_text(*copper))
        }
        Event::Spared { person, .. } => {
            format!("{} is left to get up.", person_name(world, *person))
        }
        _ => unreachable!("held_and_hired_line is only called for its own events"),
    }
}

/// The line for wounds, kills, items, places, schedules and the clock.
pub(super) fn body_and_clock_line(world: &World, event: &Event) -> String {
    match event {
        Event::WoundTaken { person, severity } => format!(
            "{} has a {} wound.",
            person_name(world, *person),
            severity.name()
        ),
        Event::WoundHealed { person, severity } => format!(
            "{}'s {} wound has healed.",
            person_name(world, *person),
            severity.name()
        ),
        Event::Killed { person, by } => match by {
            Some(by) => format!(
                "{} kills {}.",
                person_name(world, *by),
                person_name(world, *person)
            ),
            None => format!("{} dies.", person_name(world, *person)),
        },
        Event::Attacked { person, by } => match by {
            Some(by) => format!(
                "{} attacks {}.",
                person_name(world, *by),
                person_name(world, *person)
            ),
            None => format!("{} is attacked.", person_name(world, *person)),
        },
        Event::CrimeResolved { id, status } => {
            format!("Crime record {} is {}.", id.0, status.name())
        }
        Event::AttitudeChanged { person, index } => format!(
            "{}'s attitude toward the player is now {index}.",
            person_name(world, *person)
        ),
        Event::Equipped { person, item, slot } => format!(
            "{} equips the {item} on the {slot}.",
            person_name(world, *person)
        ),
        Event::Unequipped { person, item, slot } => format!(
            "{} takes the {item} off the {slot} and puts it back in the pack.",
            person_name(world, *person)
        ),
        Event::Dropped {
            item,
            count,
            in_wagon: true,
        } => format!("The party leaves {item} ×{count} in the wagon."),
        Event::Dropped { item, count: 1, .. } => format!("The party leaves the {item} behind."),
        Event::Dropped { item, count, .. } => format!("The party leaves {item} ×{count} behind."),
        Event::Used { person, item } => {
            format!("{} uses the {item}.", person_name(world, *person))
        }
        Event::EffectFired {
            person,
            item,
            kind,
            payload,
        } => format!(
            "{}'s {item}, {}, {}.",
            person_name(world, *person),
            kind.name(),
            payload.note()
        ),
        Event::PlaceAdded {
            place,
            from,
            length,
            ..
        } => {
            let key = world.place(*place).map_or("?", |p| p.key.as_str());
            format!(
                "{} [{}] is added to the map, {} from {}.",
                world.place_name(*place),
                key,
                length,
                world.place_name(*from)
            )
        }
        Event::ScheduleChanged { person } => {
            format!("{} keeps a new schedule.", person_name(world, *person))
        }
        Event::Waited { hours, .. } => format!("The party waits {hours} hours."),
        Event::Stepped { .. } => "An hour passes.".to_string(),
        Event::TimeModeChanged { mode } => format!("The clock is now {mode}."),
        Event::TimeScaleChanged { scale } => format!("The clock runs at {scale}× real time."),
        _ => unreachable!("body_and_clock_line is only called for its own events"),
    }
}
