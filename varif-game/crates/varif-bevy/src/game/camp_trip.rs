//! The way back to a camp left standing, and the question the map asks about
//! it (plan track T6).
//!
//! Setting out by the map with the camp standing asks first
//! ([`PartyPage::PackFirst`]). Packing it up goes back to it, however far,
//! and on from there; leaving it leaves it with whoever and whatever is in
//! it. It is asked once, until the company is together again.

use bevy::prelude::*;
use varif_core::{CaptivePage, Command, Event, World as VarifWorld};

use super::commands::{CoreEvent, GameCommand};
use super::marks::SelectedPin;
use super::mode::Mode;
use super::playback::PlaybackQueue;
use super::travel::{may_read, HudAction, PartyPage, PartyPageOpen, SelectedPlace, Watching};
use super::{GameWorld, WorldGeneration};

/// Where the party stands with its camp.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CampTrip {
    /// The party is on its way back to the camp, whatever place is picked.
    pub bound: bool,
    /// It will pack the camp up when it gets there.
    pack: bool,
    /// The player has said to leave it standing.
    settled: bool,
    /// Once the way is clear, set out as if Travel were pressed again.
    set_out: bool,
}

impl CampTrip {
    /// Whether setting out by the map should first ask about the camp.
    pub fn must_ask(&self, world: &VarifWorld) -> bool {
        world.camped && can_leave(world)
            || !self.bound
                && !self.settled
                && (world.standing_camp.as_ref())
                    .is_some_and(|camp| camp.pitched && camp.coming.is_none())
    }

    /// The player picked the camp to go to.
    pub fn go_to_camp(&mut self) {
        (self.bound, self.set_out) = (true, false);
    }

    /// The player picked nothing: the camp is not where they are going.
    pub fn go_elsewhere(&mut self) {
        (self.bound, self.pack) = (false, false);
    }

    /// The player would pack the camp up before going on. Gives the command
    /// for that when they are in it.
    pub(super) fn pack_first(&mut self, world: &VarifWorld) -> Option<Command> {
        self.set_out = true;
        if world.camped {
            return Some(Command::PackUp);
        }
        (self.bound, self.pack) = (true, true);
        None
    }

    /// The player would leave the camp standing and go on. Gives the command
    /// for that when they are in it.
    pub(super) fn leave_standing(&mut self, world: &VarifWorld) -> Option<Command> {
        (self.settled, self.set_out) = (true, true);
        world.camped.then_some(Command::LeaveCamp {
            split: varif_core::Split::ByHeads,
        })
    }
}

/// Whether the camp the party is in could be left standing.
pub fn can_leave(world: &VarifWorld) -> bool {
    world.camped && world.standing_camp.is_none() && world.camp_page().is_some()
}

/// The question, while there is a camp to ask about. PLACEHOLDER words.
pub(super) fn question(world: &VarifWorld) -> Option<CaptivePage> {
    let stands = world.standing_camp.as_ref().is_some_and(|c| c.pitched);
    if !world.camped && !stands {
        return None;
    }
    let mut lines = vec!["Pack it up first?".to_string()];
    if !world.camped {
        lines.push("You would go back to it, and on from there.".to_string());
    }
    Some(CaptivePage {
        title: "Your camp is still standing".to_string(),
        lines,
        choices: Vec::new(),
    })
}

/// What the page offers that is no command of the world's. PLACEHOLDER words.
pub fn acts(page: PartyPage, world: &VarifWorld) -> Vec<(HudAction, &'static str)> {
    match page {
        PartyPage::PackFirst => {
            let mut acts = vec![(HudAction::PackFirst, "Pack it up first")];
            if !world.camped || can_leave(world) {
                acts.push((HudAction::LeaveStanding, "Leave it standing"));
            }
            acts
        }
        PartyPage::Camp if world.standing_camp.is_some() && world.camp_is_near().is_none() => {
            vec![(HudAction::ToCamp, "Make for it when you next travel")]
        }
        _ => Vec::new(),
    }
}

/// Goes on with what the player agreed to, once nothing is playing out: packs
/// the camp up when the party is back in it, and sets out.
pub(super) fn go_on(
    game: Res<GameWorld>,
    queue: Option<Res<PlaybackQueue>>,
    mode: Option<Res<State<Mode>>>,
    mut trip: ResMut<CampTrip>,
    watching: Res<Watching>,
    mut orders: MessageWriter<GameCommand>,
    mut actions: MessageWriter<HudAction>,
) {
    if !trip.set_out && !trip.pack {
        return;
    }
    let world = &game.0;
    let busy = queue.is_some_and(|queue| queue.0.busy());
    if !may_read(world, mode.as_deref().map(State::get), busy) || world.pressing_page().is_some() {
        return;
    }
    if trip.pack && world.standing_camp.is_none() {
        (trip.pack, trip.bound, trip.set_out) = (false, false, true);
        if world.camped {
            orders.write(GameCommand(Command::PackUp));
            return;
        }
    }
    if trip.set_out {
        trip.set_out = false;
        // As they asked to see it when they set out.
        actions.write(match watching.wanted {
            true => HudAction::Watch,
            false => HudAction::Travel,
        });
    }
}

/// Forgets the answer once the company is together again, gives up the way
/// back for a place the player picks, and puts the camp's page away when the
/// party leaves the camp or comes back to it.
pub(super) fn follow_the_camp(
    game: Res<GameWorld>,
    (mut selected, mut pin): (ResMut<SelectedPlace>, ResMut<SelectedPin>),
    generation: Option<Res<WorldGeneration>>,
    mut trip: ResMut<CampTrip>,
    mut party: ResMut<PartyPageOpen>,
    mut events: MessageReader<CoreEvent>,
    mut stood: Local<bool>,
) {
    let stands = game.0.standing_camp.is_some();
    if generation.is_some_and(|generation| generation.is_changed()) {
        *trip = CampTrip::default();
        *stood = stands;
    }
    if std::mem::replace(&mut *stood, stands) && !stands {
        (trip.bound, trip.settled) = (false, false);
    }
    let picked = selected.is_changed() && selected.0.is_some();
    if trip.bound && !trip.pack {
        if picked && !trip.is_changed() {
            trip.bound = false;
        } else if trip.is_changed() {
            // One destination at a time.
            selected.set_if_neq(SelectedPlace(None));
            pin.set_if_neq(SelectedPin(None));
        }
    }
    let moved = |e: &CoreEvent| matches!(e.0, Event::CampLeft { .. } | Event::CampJoined { .. });
    if events.read().any(moved) && party.0 == Some(PartyPage::Camp) {
        party.0 = None;
    }
}
