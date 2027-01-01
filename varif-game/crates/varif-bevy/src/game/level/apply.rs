//! Applying level actions to the bubble and the world.

use super::*;

/// Applies [`LevelAction`]s to [`ActiveBubble`] and [`GameWorld`], and keeps
/// [`ActiveBubble`] consistent with world loads, title exits, and camping: a
/// party that pitches camp on the ground stays there, at its own fire.
pub(super) fn apply_level_actions(
    reads: LevelReads,
    writes: LevelWrites,
    mut actions: MessageReader<LevelAction>,
    outcome: LevelOutcome,
    mut seen_generation: Local<Option<u32>>,
    mut auto_dropped_for_mode: Local<bool>,
    // The second: the party left the ground to travel, and has yet to stand
    // on it again.
    // The third: it came to the point it was going to across country.
    (mut was_camped, mut travelling, mut reached): (
        Local<bool>,
        Local<bool>,
        Local<Option<Crossed>>,
    ),
) {
    let LevelReads {
        view,
        mode,
        generation,
        ground,
        queue,
        selected,
    } = reads;
    let LevelWrites {
        mut game,
        mut bubble,
        mut map_open,
        mut note,
        mut pin,
        mut watching,
        mut pending,
    } = writes;
    let LevelOutcome {
        mut events,
        mut refused,
    } = outcome;
    let current_gen = generation.0;
    if *seen_generation != Some(current_gen) {
        *seen_generation = Some(current_gen);
        bubble.0 = None;
        *auto_dropped_for_mode = false;
        *was_camped = game.0.camped;
        *travelling = false;
        *reached = None;
    }

    // A loaded save's bubble (step 70), once the loaded world's ground is
    // built: the party stands where it stood when it was saved. A save loaded
    // from the title waits until the title is left, which pulls a party out.
    let on_title = mode.as_deref().is_some_and(|m| *m.get() == Mode::Title);
    let ready = ground
        .as_deref()
        .filter(|g| g.generation == current_gen && !on_title);
    if let Some(ground) = ready {
        if let Some(save) = pending.0.take() {
            match save.restore(&ground.gen) {
                Ok((_, restored, edited)) => {
                    bubble.0 = restored;
                    *auto_dropped_for_mode = true;
                    if let Some(open) = map_open.as_mut() {
                        open.set_if_neq(MapOpen(false));
                    }
                    if let (Some(text), Some(note)) = (edited, note.as_mut()) {
                        note.0 = Some(text);
                    }
                }
                Err(error) => {
                    if let Some(note) = note.as_mut() {
                        note.0 = Some(format!("The save's ground could not be restored: {error}."));
                    }
                }
            }
        }
    }

    // Pitching a camp puts the player at their seat in it, and packing up
    // puts the party back where it halted.
    let pitched_or_packed = std::mem::replace(&mut *was_camped, game.0.camped) != game.0.camped;
    if let (true, Some(active), Some(ground)) = (pitched_or_packed, bubble.0.as_mut(), ready) {
        if let Ok(there) = Bubble::drop_in(&game.0, &ground.gen) {
            *active = there;
        }
    }

    // Pull out automatically if the party entered the title/editor.
    let mode_val = mode.as_deref().map(|m| *m.get());
    if matches!(mode_val, Some(Mode::Title | Mode::Editor)) {
        if bubble.0.is_some() {
            bubble.0 = None;
        }
        if matches!(mode_val, Some(Mode::Title)) {
            *auto_dropped_for_mode = false;
        }
        *travelling = false;
    }

    // In 3D view, automatically drop into a town with a grid when first leaving
    // the title screen so the player starts standing in Sthepenhall, or into a
    // camp that a save was made in.
    if view.as_deref() == Some(&View::ThreeD)
        && !*auto_dropped_for_mode
        && matches!(mode_val, Some(Mode::Place | Mode::Camp))
        && !map_open.as_deref().is_some_and(|m| m.0)
        && bubble.0.is_none()
    {
        if let Some(ground) = ground.as_deref() {
            if can_drop_in(&game.0, &ground.gen) {
                if let Ok(dropped) = Bubble::drop_in(&game.0, &ground.gen) {
                    bubble.0 = Some(dropped);
                    *auto_dropped_for_mode = true;
                }
            }
        }
    }

    let busy = queue.as_deref().is_some_and(|q| q.0.busy());
    let Some(ground) = ground.as_deref() else {
        actions.clear();
        return;
    };

    // On a road with no drawn shape there is only the map to see it on.
    if *travelling && !busy && !can_drop_in(&game.0, &ground.gen) {
        if let Some(watching) = watching.as_mut().filter(|watching| watching.wanted) {
            watching.wanted = false;
        }
    }

    // The leg is over: the party stands on the ground again, still holding
    // the map unless it is where it was going. A road with no drawn shape has
    // no ground, and there the map stays up close until the next leg.
    if *travelling && bubble.0.is_some() {
        *travelling = false;
    }
    if *travelling && !busy && can_drop_in(&game.0, &ground.gen) {
        *travelling = false;
        if let Ok(there) = Bubble::drop_in(&game.0, &ground.gen) {
            bubble.0 = Some(there);
            let wanted = selected.and_then(|selected| selected.0);
            let reached = reached.take();
            if let (Some(reached), Some(pin)) = (&reached, pin.as_mut()) {
                pin.0 = None;
                if let Some(note) = note.as_mut().filter(|_| reached.short) {
                    note.0 = Some(NEAREST_NOTE.to_string());
                }
            }
            let arrived = reached.is_some()
                || !game.0.away() && wanted.is_none_or(|to| to == game.0.party_at);
            if let Some(open) = map_open.as_mut().filter(|_| arrived || game.0.camped) {
                open.set_if_neq(MapOpen(false));
            }
        }
    }

    let watched = watching.as_ref().is_some_and(|watching| watching.wanted);
    let mut acting = Acting {
        game: &mut game.0,
        bubble: &mut bubble.0,
        gen: &ground.gen,
        map_open: &mut map_open,
        note: &mut note,
        events: &mut events,
        refused: &mut refused,
        travelling: &mut travelling,
        reached: &mut reached,
        busy,
        watched,
        held_up: false,
    };
    for action in actions.read() {
        acting.act(action);
    }
    if let Some(watching) = watching.as_mut() {
        if watching.under_way != *travelling {
            watching.under_way = *travelling;
        }
    }
}

/// What the level's actions work on, one after another in a frame.
struct Acting<'a, 'w> {
    game: &'a mut VarifWorld,
    bubble: &'a mut Option<Bubble>,
    gen: &'a WorldGen,
    map_open: &'a mut Option<ResMut<'w, MapOpen>>,
    note: &'a mut Option<ResMut<'w, HudNote>>,
    events: &'a mut MessageWriter<'w, CoreEvent>,
    refused: &'a mut MessageWriter<'w, CommandRefused>,
    travelling: &'a mut bool,
    reached: &'a mut Option<Crossed>,
    busy: bool,
    watched: bool,
    /// Something stopped the party on one of the steps it took this frame,
    /// and the rest of them start from where it is not.
    held_up: bool,
}

impl Acting<'_, '_> {
    /// Carries out one action.
    fn act(&mut self, action: &LevelAction) {
        match *action {
            LevelAction::DropIn => {
                if self.busy || self.bubble.is_some() {
                    return;
                }
                if self.game.conversation.is_some() || self.game.fight.is_some() {
                    if let Some(note) = self.note.as_mut() {
                        note.0 = Some("Cannot drop in right now.".to_string());
                    }
                    return;
                }
                match Bubble::drop_in(self.game, self.gen) {
                    Ok(dropped) => {
                        *self.bubble = Some(dropped);
                        if let Some(open) = self.map_open.as_mut() {
                            open.set_if_neq(MapOpen(false));
                        }
                        if let Some(note) = self.note.as_mut() {
                            note.set_if_neq(HudNote(None));
                        }
                    }
                    Err(err) => {
                        if let Some(note) = self.note.as_mut() {
                            note.0 = Some(format!("Cannot drop in: {err}."));
                        }
                    }
                }
            }
            LevelAction::CrossTo(to) => {
                if self.busy {
                    return;
                }
                match travel_across(self.game, self.gen, to, LONGEST_ORDER) {
                    Ok(crossed) => {
                        self.events
                            .write_batch(crossed.events.iter().cloned().map(CoreEvent));
                        *self.bubble = None;
                        *self.travelling = true;
                        *self.reached = crossed.arrived.then_some(crossed);
                        if let Some(open) = self.map_open.as_mut() {
                            open.set_if_neq(MapOpen(!self.watched));
                        }
                    }
                    Err(err) => {
                        self.refused.write(CommandRefused(err));
                    }
                }
            }
            LevelAction::LeaveGround => {
                *self.bubble = None;
                *self.travelling = true;
                if let Some(open) = self.map_open.as_mut() {
                    open.set_if_neq(MapOpen(!self.watched));
                }
            }
            LevelAction::TakeRoad(dest) | LevelAction::FindRoad(dest) => {
                if self.busy {
                    return;
                }
                let go = match *action {
                    LevelAction::FindRoad(_) => back_to_the_road,
                    _ => travel_toward,
                };
                match go(self.game, self.gen, dest, LONGEST_ORDER) {
                    Ok(ev) => {
                        self.events.write_batch(ev.into_iter().map(CoreEvent));
                        *self.bubble = None;
                        *self.travelling = true;
                        if let Some(open) = self.map_open.as_mut() {
                            open.set_if_neq(MapOpen(!self.watched));
                        }
                    }
                    Err(err) => {
                        self.refused.write(CommandRefused(err));
                    }
                }
            }
            LevelAction::SetOut(toward) => {
                if self.busy {
                    return;
                }
                let Some(active) = self.bubble.as_mut() else {
                    return;
                };
                match active.set_out(self.game, self.gen, toward) {
                    Ok(ev) => {
                        self.events.write_batch(ev.into_iter().map(CoreEvent));
                    }
                    Err(BubbleError::Refused(err)) => {
                        self.refused.write(CommandRefused(err));
                    }
                    Err(err) => {
                        if let Some(note) = self.note.as_mut() {
                            note.0 = Some(format!("{err}."));
                        }
                    }
                }
            }
            LevelAction::Hunt => {
                if self.busy {
                    return;
                }
                let Some(active) = self.bubble.as_mut() else {
                    return;
                };
                // One of a great herd, where the herd is nearer.
                let herd = active
                    .herd_in_sight(self.game, self.gen)
                    .map(|(_, far)| far);
                let hunted = match (nearest_game(active), herd) {
                    (Some((prey, far)), herd) if herd.is_none_or(|herd| far <= herd) => {
                        active.hunt(self.game, prey)
                    }
                    (_, Some(_)) => active.hunt_herd(self.game, self.gen),
                    (_, None) => Err(BubbleError::OutOfSight),
                };
                match hunted {
                    Ok(ev) => {
                        self.events.write_batch(ev.into_iter().map(CoreEvent));
                    }
                    Err(BubbleError::Refused(err)) => {
                        self.refused.write(CommandRefused(err));
                    }
                    Err(err) => {
                        if let Some(note) = self.note.as_mut() {
                            note.0 = Some(if err == BubbleError::OutOfSight {
                                "There is nothing to hunt in sight.".to_string()
                            } else {
                                format!("{err}.")
                            });
                        }
                    }
                }
            }
            LevelAction::Gather(_) | LevelAction::Harvest(_) | LevelAction::Tame(_) => {
                if self.busy {
                    return;
                }
                let Some(active) = self.bubble.as_mut() else {
                    return;
                };
                let gathered = match *action {
                    LevelAction::Gather(cell) => active.gather(self.game, self.gen, cell),
                    LevelAction::Harvest(id) => active.harvest(self.game, id),
                    LevelAction::Tame(wild) => active.tame(self.game, self.gen, wild),
                    _ => return,
                };
                match gathered {
                    Ok(ev) => {
                        self.events.write_batch(ev.into_iter().map(CoreEvent));
                    }
                    Err(BubbleError::Refused(err)) => {
                        self.refused.write(CommandRefused(err));
                    }
                    Err(err) => {
                        if let Some(note) = self.note.as_mut() {
                            note.0 = Some(format!("{err}."));
                        }
                    }
                }
            }
            LevelAction::Step(_) | LevelAction::StepPaying(..) => {
                if self.busy || self.held_up {
                    return;
                }
                let Some(active) = self.bubble.as_mut() else {
                    return;
                };
                let (to, quarters) = match *action {
                    LevelAction::StepPaying(to, quarters) => (to, Some(quarters)),
                    LevelAction::Step(to) => (to, None),
                    _ => unreachable!(),
                };
                match active.step_paying(self.game, self.gen, to, quarters) {
                    Ok(ev) => {
                        self.held_up = active.party != to
                            || ev.iter().any(|event| {
                                matches!(
                                    event,
                                    Event::RoadEncounter { .. } | Event::FightBegan { .. }
                                )
                            });
                        self.events.write_batch(ev.into_iter().map(CoreEvent));
                    }
                    Err(BubbleError::Refused(err)) => {
                        self.held_up = true;
                        self.refused.write(CommandRefused(err));
                    }
                    Err(err) => {
                        self.held_up = true;
                        if let Some(note) = self.note.as_mut() {
                            note.0 = Some(format!("{err}."));
                        }
                    }
                }
            }
        }
    }
}
