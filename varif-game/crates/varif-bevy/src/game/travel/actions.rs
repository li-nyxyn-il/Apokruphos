//! Carrying out the HUD's actions, and the pages and notes they leave.

use super::*;

/// Turns the HUD's actions into commands. Only Skip and Continue work while
/// the queue plays, and an open page can always be closed.
pub(crate) fn perform_actions(
    mut actions: MessageReader<HudAction>,
    reads: ActionReads,
    writes: ActionWrites,
    mut commands: MessageWriter<GameCommand>,
    mut level_actions: Option<MessageWriter<LevelAction>>,
) {
    let ActionReads {
        game,
        selected,
        view,
        bubble,
        ground,
        mode,
    } = reads;
    let ActionWrites {
        mut plan,
        mut queue,
        mut note,
        mut no_room,
        mut camp,
        mut trip,
        mut dusk,
        mut map_open,
        mut pin,
        mut watching,
        mut sighting,
        mut auto,
        generation,
        mut pages,
    } = writes;
    let is_3d = view.as_deref() == Some(&crate::View::ThreeD);
    let dropped_in = bubble.as_deref().is_some_and(|b| b.is_dropped_in());
    for action in actions.read() {
        let busy = queue.as_ref().is_some_and(|queue| queue.0.busy());
        // Watching the way is travelling, seen another way.
        let action = match action {
            HudAction::Travel | HudAction::Watch if !busy => {
                watching.wanted = is_3d && *action == HudAction::Watch;
                &HudAction::Travel
            }
            action => action,
        };
        if !matches!(action, HudAction::Sight) && sighting.0 {
            sighting.0 = false;
        }
        let command = match action {
            HudAction::Skip => {
                if let Some(queue) = queue.as_mut() {
                    queue.0.skip();
                }
                continue;
            }
            HudAction::Continue => {
                if let Some(queue) = queue.as_mut() {
                    queue.0.continue_after_card();
                }
                continue;
            }
            // One page is open at a time.
            HudAction::Journal
            | HudAction::Pylgrym
            | HudAction::Pack
            | HudAction::Company
            | HudAction::Camp
            | HudAction::Evening
            | HudAction::Captives
            | HudAction::Dead
            | HudAction::Settings => {
                let mode = mode.as_deref().map(State::get);
                pages.open(action, may_read(&game.0, mode, busy), is_3d, &game.0);
                continue;
            }
            // The settings' own ([`crate::settings`]).
            HudAction::NarrowView
            | HudAction::WidenView
            | HudAction::SlowerWalk
            | HudAction::FasterWalk
            | HudAction::Choose(_)
            | HudAction::Audio(_)
            | HudAction::FightsLive(_) => continue,
            // The 3D view's own.
            HudAction::Stargaze | HudAction::PassHour => continue,
            // On the way, the map and the world take turns.
            HudAction::ToggleMap if busy && watching.under_way => {
                watching.wanted = !watching.wanted;
                map_open.set_if_neq(MapOpen(!watching.wanted));
                continue;
            }
            _ if busy => continue,
            HudAction::Watch => continue,
            HudAction::KeepMark => match pin.0.clone() {
                Some(Pin::Point { cell, name }) => {
                    let (command, mark) = marks::keep(&game.0, cell, name);
                    pin.0 = Some(mark);
                    command
                }
                _ => continue,
            },
            HudAction::RubOut => match &pin.0 {
                Some(Pin::Mark(key)) => Command::Unmark { key: key.clone() },
                _ => continue,
            },
            HudAction::Sight => {
                if !sighting.0 && !game.0.carries_map() {
                    note.0 = Some(NO_MAP_NOTE.to_string());
                } else if sighting.0 || (is_3d && dropped_in && !map_open.0) {
                    sighting.0 = !sighting.0;
                }
                continue;
            }
            HudAction::AutoWalk if auto.is_on() => {
                auto.stop();
                continue;
            }
            HudAction::AutoWalk => {
                let gen = ground.as_deref().map(|ground| &*ground.gen);
                let (Some(gen), Some(generation), true) =
                    (gen, generation.as_deref(), is_3d && dropped_in)
                else {
                    continue;
                };
                let set_out = Goal::picked(&game.0, &selected, &pin)
                    .ok_or_else(|| TravelProblem::NoDestination.note().to_string())
                    .and_then(|goal| auto.set_out(&game.0, gen, goal, generation.0));
                camp.put_away(&mut note);
                match set_out {
                    Ok(()) => {
                        note.set_if_neq(HudNote(None));
                        map_open.set_if_neq(MapOpen(false));
                    }
                    Err(why) => note.0 = Some(why),
                }
                continue;
            }
            HudAction::ToggleMap => {
                match level_actions.as_mut().filter(|_| is_3d) {
                    // With no ground under the party there is only the map.
                    Some(level) if !dropped_in => {
                        level.write(LevelAction::DropIn);
                    }
                    Some(_) if !map_open.0 && !game.0.carries_map() => {
                        note.0 = Some(NO_MAP_NOTE.to_string());
                    }
                    _ => {
                        camp.put_away(&mut note);
                        map_open.0 = !map_open.0;
                    }
                }
                continue;
            }
            HudAction::Travel
                if trip.must_ask(&game.0)
                    && (selected.0.is_some()
                        || pin.0.is_some()
                        || !plan.0.is_empty()
                        || game.0.journey.is_some()) =>
            {
                if let Some(party) = pages.party.as_mut() {
                    party.0 = Some(PartyPage::PackFirst);
                }
                continue;
            }
            HudAction::PackFirst | HudAction::LeaveStanding | HudAction::ToCamp => {
                if let Some(party) = pages.party.as_mut() {
                    party.0 = None;
                }
                let command = match action {
                    HudAction::PackFirst => trip.pack_first(&game.0),
                    HudAction::LeaveStanding => trip.leave_standing(&game.0),
                    _ => {
                        trip.go_to_camp();
                        None
                    }
                };
                match command {
                    Some(command) => command,
                    None => continue,
                }
            }
            HudAction::Travel if trip.bound => match game.0.camp_leg(LONGEST_ORDER) {
                Ok(CampLeg::Join) => Command::JoinCamp,
                Ok(CampLeg::Across(road)) => {
                    if let Some(level) = level_actions.as_mut() {
                        level.write(LevelAction::FindRoad(road));
                    }
                    continue;
                }
                Ok(CampLeg::Order(order)) => {
                    if is_3d {
                        if let Some(level) = level_actions.as_mut() {
                            level.write(LevelAction::LeaveGround);
                        }
                    }
                    let gen = ground.as_deref().map(|ground| &*ground.gen);
                    stop_before_dark(&game.0, gen, order, &mut dusk)
                }
                Err(error) => {
                    note.0 = Some(format!("Refused: {error}."));
                    continue;
                }
            },
            HudAction::Travel if pin.cell(&game.0).is_some() => {
                if let (Some(level), Some(to)) = (level_actions.as_mut(), pin.cell(&game.0)) {
                    level.write(LevelAction::CrossTo(to));
                }
                continue;
            }
            HudAction::Travel => match travel_order(
                &game.0,
                ground.as_deref().map(|ground| &*ground.gen),
                &mut plan.0,
                selected.0,
            ) {
                Ok(TravelOrder::Across(dest)) => {
                    if let Some(level) = level_actions.as_mut() {
                        level.write(LevelAction::TakeRoad(dest));
                    }
                    continue;
                }
                Ok(TravelOrder::Along(command)) => {
                    if is_3d {
                        if let Some(level) = level_actions.as_mut() {
                            level.write(LevelAction::LeaveGround);
                        }
                    }
                    let gen = ground.as_deref().map(|ground| &*ground.gen);
                    stop_before_dark(&game.0, gen, command, &mut dusk)
                }
                Err(problem) => {
                    note.0 = Some(problem.note().to_string());
                    continue;
                }
            },
            HudAction::NoCamp => {
                camp.put_away(&mut note);
                continue;
            }
            HudAction::MakeCamp if camp.is_showing() => match camp.put_away(&mut note) {
                Some(layout) => Command::PitchCamp { layout },
                None => continue,
            },
            HudAction::MakeCamp => {
                let stands = bubble.as_deref().and_then(|b| b.0.as_ref());
                let planned = ground
                    .as_deref()
                    .filter(|_| game.0.may_camp().is_ok())
                    .map(|ground| plan_camp(&game.0, &ground.gen, stands.map(|b| b.party)));
                match planned {
                    Some(Ok(layout)) => match stands {
                        Some(bubble) if is_3d => {
                            camp.show(bubble.party, layout, &mut note);
                            continue;
                        }
                        _ => Command::PitchCamp { layout },
                    },
                    Some(Err(CampTrouble::NoRoom(why))) => {
                        note.0 = Some(why.to_string());
                        no_room.0 = Some(standing(&game.0));
                        continue;
                    }
                    // There is no ground to look at.
                    Some(Err(CampTrouble::NoGround(_))) | None => Command::MakeCamp,
                }
            }
            HudAction::RoughHalt => Command::RoughHalt,
            HudAction::Rest => Command::Rest,
            HudAction::PackUp => Command::PackUp,
            HudAction::Penance => Command::DoPenance,
            HudAction::OnPage(act) => match act.command() {
                Some(command) => command,
                // Reading, which the page does by itself.
                None => continue,
            },
            HudAction::Study(tongue) => Command::Study { tongue: *tongue },
            HudAction::SpeakRite => match game.0.camp_rites().into_iter().next() {
                Some(rite) => Command::SpeakRite {
                    speaker: rite.speaker,
                    spirit: rite.spirit,
                },
                None => continue,
            },
            HudAction::LeaveCaravan => Command::LeaveCaravan,
            HudAction::Go(mode) => Command::SetTravelMode { mode: *mode },
            HudAction::ToggleClock => Command::SetTimeMode {
                mode: game.0.time_mode.other(),
            },
        };
        commands.write(GameCommand(command));
    }
}

/// Closes the open page when something else takes the screen,
/// such as a fight forced from the dev menu or a loaded save that is in one,
/// and a stall once the talk with its merchant is over.
pub(super) fn close_pages(
    game: Res<GameWorld>,
    queue: Option<Res<PlaybackQueue>>,
    mode: Option<Res<State<Mode>>>,
    (mut journal, mut pylgrym): (ResMut<JournalOpen>, ResMut<PylgrymOpen>),
    mut pack: ResMut<PackOpen>,
    mut settings: ResMut<SettingsOpen>,
    (mut party, mut events): (ResMut<PartyPageOpen>, MessageReader<CoreEvent>),
) {
    let waited = |CoreEvent(event): &CoreEvent| matches!(event, Event::WaitedFor { .. });
    if events.read().filter(|event| waited(event)).count() > 0 {
        // The clock stands still behind a page, and they are to run in.
        party.0 = None;
    }
    let busy = queue.is_some_and(|queue| queue.0.busy());
    let free = may_read(&game.0, mode.as_deref().map(State::get), busy);
    if journal.0 && !free {
        journal.0 = false;
    }
    if pylgrym.0 && !free {
        pylgrym.0 = false;
    }
    if let Some(page) = party.0 {
        let free = free && game.0.fight.is_none();
        let stays = free && game.0.pressing_page().is_none() && page.of(&game.0).is_some();
        if !stays {
            party.0 = None;
        }
    }
    if settings.0 && !free {
        settings.0 = false;
    }
    let stays = match pack.0 {
        None => true,
        Some(PackPage::Own) => free,
        Some(PackPage::Stall(person)) => {
            game.0.conversation == Some(person) && game.0.fight.is_none()
        }
    };
    if !stays {
        pack.0 = None;
    }
}

/// What the note says of an event, for the few that nothing else on the
/// screen shows: how a rite over a haunt went, the work of a camp,
/// what was gathered, leaguestones, a captive's luck, the dead, and who is paid, leaves or asks
/// to.
pub(super) fn outcome_words(world: &VarifWorld, event: &Event) -> Option<String> {
    matches!(
        event,
        Event::RiteSpoken { .. }
            | Event::HauntEnded { .. }
            | Event::PlaceMarked { .. }
            | Event::MarkRemoved { .. }
            | Event::LitanyTaught { .. }
            | Event::WatchSet { .. }
            | Event::JobSet { .. }
            | Event::ActMinded { .. }
            | Event::Cooked { .. }
            | Event::Tended { .. }
            | Event::Scouted { .. }
            | Event::GoingChosen { .. }
            | Event::SentOut { .. }
            | Event::WaitedFor { .. }
            | Event::CameBack { .. }
            | Event::LeaguestoneReached { .. }
            | Event::CampedAtLeaguestone
            | Event::RansomSent { .. }
            | Event::EscapeFailed { .. }
            | Event::Freed { .. }
            | Event::BloodPricePaid { .. }
            | Event::RobbersPaid { .. }
            | Event::CaptiveGone { .. }
            | Event::Dead { .. }
            | Event::WalkedOut { .. }
            | Event::Forgot { .. }
            | Event::WentOnAlone { .. }
            | Event::DoneAtNight { .. }
            | Event::AsksToSpeak { .. }
            | Event::CompanionAnswered { .. }
            | Event::WagesPaid { .. }
            | Event::WagesMissed { .. }
            | Event::CampLeft { .. }
            | Event::CampJoined { .. }
            | Event::CampSentFor { .. }
            | Event::CampArrived { .. }
            | Event::PutInCharge { .. }
            | Event::WarnedAtCamp { .. }
            | Event::Hired { .. }
            | Event::BandLetGo { .. }
            | Event::BandHandedOver { .. }
            | Event::BandLeaves(_)
            | Event::Gathered { .. }
            | Event::FlasksFilled { .. }
            | Event::LeaguestoneRead { .. }
            | Event::Harvested { .. }
            | Event::AteFromHand { .. }
            | Event::Tamed { .. }
    )
    .then(|| varif_core::text::event_line(world, event))
}

impl Pages<'_> {
    /// Opens the page that `action` asks for, when none is open and the
    /// party `may` read.
    fn open(&mut self, action: &HudAction, may: bool, is_3d: bool, world: &VarifWorld) {
        let party_open = self.party.as_ref().is_some_and(|open| open.0.is_some());
        let none_open = !self.journal.0
            && !self.pylgrym.0
            && self.pack.0.is_none()
            && !self.settings.0
            && !party_open;
        let open = none_open && may;
        match action {
            HudAction::Journal => {
                self.journal.set_if_neq(JournalOpen(open));
            }
            HudAction::Pylgrym => {
                self.pylgrym.set_if_neq(PylgrymOpen(open));
            }
            HudAction::Pack => {
                self.pack
                    .set_if_neq(PackOpen(open.then_some(PackPage::Own)));
            }
            HudAction::Company
            | HudAction::Camp
            | HudAction::Evening
            | HudAction::Captives
            | HudAction::Dead => {
                if let Some(party) = self.party.as_mut() {
                    let page = match action {
                        HudAction::Company => PartyPage::Company,
                        HudAction::Camp => PartyPage::Camp,
                        HudAction::Evening => PartyPage::Evening,
                        HudAction::Dead => PartyPage::Dead,
                        _ => PartyPage::Captives,
                    };
                    let at_peace = world.fight.is_none();
                    let any = open && at_peace && page.of(world).is_some();
                    party.set_if_neq(PartyPageOpen(any.then_some(page)));
                }
            }
            // Its choices are the 3D view's alone.
            _ => {
                self.settings.set_if_neq(SettingsOpen(open && is_3d));
            }
        }
    }
}
