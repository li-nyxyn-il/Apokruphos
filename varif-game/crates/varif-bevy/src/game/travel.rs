//! What the player asks for from the HUD, turned into commands: travel
//! toward the selected place leg by leg, camp, rest, pack up, and the
//! playback controls.
//!
//! Commands wait while the playback queue plays (design, "The sync
//! layer"). Skip and Continue are for the queue itself, so they always work.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{
    good_ground_before_dark, plan_camp, quickest_way, CampLeg, CampTrouble, CaptivePage, Command,
    Distance, Event, GameMinutes, Journey, OffRoad, PageAct, PersonId, PlaceId, Terrain, Tongue,
    TravelMode, World as VarifWorld, WorldGen, WorldTime,
};

use super::camp_plan::{follow_the_outline, CampPlan};
use super::camp_trip::{self, CampTrip};
use super::commands::{CommandRefused, CoreEvent, GameCommand};
use super::level::LevelAction;
use super::mode::Mode;
use super::playback::PlaybackQueue;
use super::world_res::GameWorld;
use super::GameSet;
use crate::settings::GraphicsChoice;

/// The longest single travel order, as the first-leg test walks: a party
/// too tired for it camps and rests. ASSUMPTION.
pub const LONGEST_ORDER: GameMinutes = GameMinutes::from_hours(8);

/// The place the player has picked on the map, if any.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectedPlace(pub Option<PlaceId>);

/// The stops still ahead on the way to the selected place, next first.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct TravelPlan(pub Vec<PlaceId>);

/// Something the player pressed on the HUD.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudAction {
    Travel,
    /// Look for room for a camp. On the ground its outline shows first, and
    /// pressed again pitches it there ([`CampPlan`]).
    MakeCamp,
    /// Put the outline away.
    NoCamp,
    /// Lie down where the party stands, where there was no room for a camp.
    RoughHalt,
    Rest,
    PackUp,
    /// Do penance to the Beyond whose krypt this is.
    Penance,
    /// Study a tongue with whoever teaches it here.
    Study(Tongue),
    /// In camp, the surest speaker says the rite over the oldest haunt that
    /// has not heard one tonight.
    SpeakRite,
    /// Walk, ride, or drive the party's own wagon from now on.
    Go(TravelMode),
    /// Give up the places in a caravan.
    LeaveCaravan,
    /// Open the page of the evening in camp, where the player says who does
    /// its work, or close it.
    Evening,
    /// Switch between turn-based and real time.
    ToggleClock,
    /// Play the queue at once.
    Skip,
    /// Close the encounter card.
    Continue,
    /// In a town, look at the map instead, or back at the town.
    ToggleMap,
    /// Open the quest journal, or close it.
    Journal,
    /// Open the Pylgrym's own page, or close it ([`crate::render::pylgrym`]).
    Pylgrym,
    /// Do what a row of that page offers.
    OnPage(PageAct),
    /// Open the party's packs, or close whatever page of the trade screen
    /// is open.
    Pack,
    /// Open the page of the party's captives, or close it.
    Captives,
    /// Open the page of the company, where the player picks who goes with
    /// them, or close it.
    Company,
    /// Open the page of the camp, to leave it standing or to see how it does
    /// without the party, or close it.
    Camp,
    /// Make for the standing camp when the party next travels.
    ToCamp,
    /// Pack the camp up before setting out, going back to it if need be.
    PackFirst,
    /// Set out and leave the camp standing.
    LeaveStanding,
    /// Open the page of the dead near the party, or close it.
    Dead,
    /// Make the first-person view narrower, or wider ([`crate::settings`]).
    NarrowView,
    WidenView,
    /// Look up at the stars, or down again
    /// ([`crate::render::view3d::stargaze`]).
    Stargaze,
    /// Let an hour pass while looking at them.
    PassHour,
    /// Open the settings page, or close it
    /// ([`crate::render::settings_page`]).
    Settings,
    /// Make one of its choices.
    Choose(GraphicsChoice),
}

/// True while the player looks at the map from inside a town. The view
/// closes it when the party leaves the place.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapOpen(pub bool);

/// True while the quest journal is open ([`crate::render::journal`]). It has
/// the keys and the pointer, and the real-time clock waits.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JournalOpen(pub bool);

/// True while the Pylgrym's page is open ([`crate::render::pylgrym`]). Like
/// the journal it has the keys and the pointer, and the real-time clock
/// waits.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PylgrymOpen(pub bool);

/// The page of the trade screen that is open ([`crate::render::trade`]), if
/// any. Like the journal it has the keys and the pointer, and the real-time
/// clock waits.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackOpen(pub Option<PackPage>);

/// True while the settings page is open ([`crate::render::settings_page`]).
/// Like the journal it has the keys and the pointer, and the real-time clock
/// waits.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsOpen(pub bool);

/// The page of the company, of its captives or of the dead, while one is open
/// ([`crate::render::captivity`]).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PartyPageOpen(pub Option<PartyPage>);

/// A page about people the player has with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyPage {
    Company,
    /// The camp the party is in, or the one it left standing.
    Camp,
    /// The evening in camp and who does its work.
    Evening,
    /// Whether to pack the camp up before setting out.
    PackFirst,
    Captives,
    Dead,
}

impl PartyPage {
    /// What it says now. `None` when there is nobody it is about.
    pub fn of(self, world: &VarifWorld) -> Option<CaptivePage> {
        match self {
            PartyPage::Company => world.company_page(),
            PartyPage::Camp => world.camp_page(),
            PartyPage::Evening => world.evening_page(),
            PartyPage::PackFirst => camp_trip::question(world),
            PartyPage::Captives => world.captives_page(),
            PartyPage::Dead => world.dead_page(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackPage {
    /// What the party carries, with no merchant.
    Own,
    /// A merchant's goods beside the party's. Open only while talking to
    /// them.
    Stall(PersonId),
}

/// Whether a page that holds the input is open: the journal, the Pylgrym's
/// page, the packs or the settings.
#[derive(SystemParam)]
pub(crate) struct OpenPages<'w> {
    journal: Option<Res<'w, JournalOpen>>,
    pylgrym: Option<Res<'w, PylgrymOpen>>,
    pack: Option<Res<'w, PackOpen>>,
    settings: Option<Res<'w, SettingsOpen>>,
    party: Option<Res<'w, PartyPageOpen>>,
}

impl OpenPages<'_> {
    pub fn any(&self) -> bool {
        self.journal.as_ref().is_some_and(|open| open.0)
            || self.pylgrym.as_ref().is_some_and(|open| open.0)
            || self.pack.as_ref().is_some_and(|open| open.0.is_some())
            || self.settings.as_ref().is_some_and(|open| open.0)
            || self.party.as_ref().is_some_and(|open| open.0.is_some())
    }

    pub fn changed(&self) -> bool {
        self.journal.as_ref().is_some_and(|open| open.is_changed())
            || self.pylgrym.as_ref().is_some_and(|open| open.is_changed())
            || self.pack.as_ref().is_some_and(|open| open.is_changed())
            || self.settings.as_ref().is_some_and(|open| open.is_changed())
            || self.party.as_ref().is_some_and(|open| open.is_changed())
    }
}

/// Whether one of those pages may be open: the game is on, nobody is talking
/// or fighting, and nothing is playing out.
pub(super) fn may_read(world: &VarifWorld, mode: Option<&Mode>, busy: bool) -> bool {
    !busy
        && world.conversation.is_none()
        && world.fight.is_none()
        && !world.pylgrym_dead()
        && !matches!(mode, Some(Mode::Title | Mode::Editor))
}

/// A line for the HUD: why the last thing asked for did not happen.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct HudNote(pub Option<String>);

/// Where the party stood when it found no room for a camp. The way out, a
/// rough halt, is offered while it still stands there.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoRoomAt(Option<Standing>);

/// Where the party stands: its place, and how far along or off a road.
type Standing = (PlaceId, Option<Journey>, Option<OffRoad>);

fn standing(world: &VarifWorld) -> Standing {
    (world.party_at, world.journey, world.off_road)
}

impl NoRoomAt {
    /// Whether the party still stands where it found no room.
    pub fn here(&self, world: &VarifWorld) -> bool {
        self.0 == Some(standing(world))
    }
}

/// Why there is no travel order to give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TravelProblem {
    /// No place is selected and no way is planned.
    NoDestination,
    /// The selected place is where the party is.
    AlreadyThere,
    /// No road leads there.
    NoWay,
}

impl TravelProblem {
    pub fn note(self) -> &'static str {
        match self {
            TravelProblem::NoDestination => "Tap a place on the map to travel there.",
            TravelProblem::AlreadyThere => "The party is already there.",
            TravelProblem::NoWay => "No road leads there.",
        }
    }
}

/// The next travel order toward `selected`, keeping the way in `plan`.
///
/// On a road, the party goes on or turns back, whichever way is the shorter
/// from where it stands; with nowhere to go it walks on to the road's end.
/// Otherwise the way is the road straight there, or the shortest of the
/// routes. Each order walks at most [`LONGEST_ORDER`], and no further than
/// the next stop. In open country the way needs the ground, and is
/// [`LevelAction::TakeRoad`]'s.
pub fn next_travel(
    world: &VarifWorld,
    plan: &mut Vec<PlaceId>,
    selected: Option<PlaceId>,
) -> Result<Command, TravelProblem> {
    if let Some(journey) = world.journey {
        let wanted = selected.or(plan.last().copied());
        // The stops from an end of the road on, and how far it all is.
        let by = |end: PlaceId, first: Distance| {
            let wanted = wanted.filter(|_| world.ride.is_none())?;
            let mut stops = vec![end];
            let mut length = first;
            if wanted != end {
                let route = world.shortest_route(end, wanted)?;
                stops.extend(route.stops);
                length += route.length;
            }
            Some((length, stops))
        };
        let on = by(journey.to, journey.left());
        let back = by(journey.from, journey.walked);
        let turns = match (&on, &back) {
            (Some(on), Some(back)) => back.0 < on.0,
            (None, Some(_)) => true,
            _ => false,
        };
        let (left, way) = if turns {
            (journey.walked, back)
        } else {
            (journey.left(), on)
        };
        *plan = way.map_or(vec![journey.to], |(_, stops)| stops);
        return Ok(Command::Travel {
            to: plan[0],
            time: world
                .travel_mode
                .time_for(Terrain::Road, left)
                .min(LONGEST_ORDER),
        });
    }

    let here = world.party_at;
    // A caravan goes its own way, whatever is picked on the map.
    if let Some(ride) = world.ride {
        *plan = world
            .shortest_route(here, ride.to)
            .ok_or(TravelProblem::NoWay)?
            .stops;
    } else if let Some(wanted) = selected {
        if wanted == here {
            plan.clear();
            return Err(TravelProblem::AlreadyThere);
        }
        // The party may stand somewhere the plan did not go through.
        let holds = plan
            .iter()
            .find(|&&stop| stop != here)
            .is_some_and(|&next| world.road_between(here, next).is_some());
        if plan.last() != Some(&wanted) || !holds {
            *plan = if world.road_between(here, wanted).is_some() {
                vec![wanted]
            } else {
                world
                    .shortest_route(here, wanted)
                    .ok_or(TravelProblem::NoWay)?
                    .stops
            };
        }
    }
    while plan.first() == Some(&here) {
        plan.remove(0);
    }

    let next = *plan.first().ok_or(TravelProblem::NoDestination)?;
    let road = world.road_between(here, next).ok_or(TravelProblem::NoWay)?;
    Ok(Command::Travel {
        to: next,
        time: world
            .travel_mode
            .time_for(Terrain::Road, road.length)
            .min(LONGEST_ORDER),
    })
}

/// When the party last meant to stop for good ground before dark. Once it has
/// stopped there it goes on when told to.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DuskHalt {
    at: Option<WorldTime>,
    /// It is still to be told.
    news: bool,
}

impl DuskHalt {
    /// Whether the party has come as far as that today.
    fn reached(&self, now: WorldTime) -> bool {
        self.at
            .is_some_and(|at| at.date == now.date && now.minute >= at.minute)
    }
}

/// What the HUD says of it. PLACEHOLDER words.
pub const DUSK_NOTE: &str = "The light is going, and there is good ground for a camp here.";

/// A travel order cut short at the last good ground before dark, once a day.
pub(super) fn stop_before_dark(
    world: &VarifWorld,
    gen: Option<&WorldGen>,
    order: Command,
    halt: &mut DuskHalt,
) -> Command {
    let (Command::Travel { to, time }, Some(gen)) = (&order, gen) else {
        return order;
    };
    let now = world.world_time();
    if halt.reached(now) || world.ride.is_some() {
        return order;
    }
    match good_ground_before_dark(world, gen, *to, *time) {
        Some(time) => {
            *halt = DuskHalt {
                at: Some(WorldTime {
                    minute: now.minute + time.minutes(),
                    ..now
                }),
                news: true,
            };
            Command::Travel { to: *to, time }
        }
        None => order,
    }
}

/// What pressing Travel does.
#[derive(Clone, Debug, PartialEq)]
enum TravelOrder {
    /// Along the road under way, or out of a place: a plain order.
    Along(Command),
    /// Over the ground to the road first, or onto another road that runs
    /// through where the party stands ([`varif_core::travel_toward`]).
    Across(PlaceId),
}

/// The order that takes the party the quickest way from where it stands.
/// The ground is not there yet in a view that has drawn none; on a road
/// the party then keeps to that road.
fn travel_order(
    world: &VarifWorld,
    gen: Option<&WorldGen>,
    plan: &mut Vec<PlaceId>,
    selected: Option<PlaceId>,
) -> Result<TravelOrder, TravelProblem> {
    if world.away() && world.ride.is_none() {
        let wanted = selected.or(plan.last().copied());
        let across = world.off_road.is_some()
            || wanted
                .zip(gen)
                .and_then(|(wanted, gen)| quickest_way(world, gen, wanted))
                .is_some_and(|way| {
                    let ends = [way.from, way.to];
                    !world
                        .journey
                        .is_some_and(|j| ends.contains(&j.from) && ends.contains(&j.to))
                });
        if across {
            let wanted = wanted.ok_or(TravelProblem::NoDestination)?;
            *plan = vec![wanted];
            return Ok(TravelOrder::Across(wanted));
        }
    }
    next_travel(world, plan, selected).map(TravelOrder::Along)
}

/// Reads the HUD's actions, outside the core, as commands or playback
/// controls.
pub struct TravelPlugin;

impl Plugin for TravelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SelectedPlace>()
            .init_resource::<TravelPlan>()
            .init_resource::<HudNote>()
            .init_resource::<NoRoomAt>()
            .init_resource::<CampPlan>()
            .init_resource::<CampTrip>()
            .init_resource::<DuskHalt>()
            .init_resource::<MapOpen>()
            .init_resource::<JournalOpen>()
            .init_resource::<PylgrymOpen>()
            .init_resource::<PackOpen>()
            .init_resource::<SettingsOpen>()
            .init_resource::<PartyPageOpen>()
            .add_message::<HudAction>()
            .add_systems(
                Update,
                (camp_trip::go_on, perform_actions)
                    .chain()
                    .in_set(GameSet::Input)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (
                    note_outcomes,
                    camp_trip::follow_the_camp,
                    close_pages,
                    follow_the_outline,
                )
                    .chain()
                    .in_set(GameSet::Sync)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

/// What the HUD's actions read: the world, the picked place, the view, the
/// bubble and the mode.
#[derive(SystemParam)]
pub(crate) struct ActionReads<'w> {
    game: Res<'w, GameWorld>,
    selected: Res<'w, SelectedPlace>,
    view: Option<Res<'w, crate::View>>,
    bubble: Option<Res<'w, super::level::ActiveBubble>>,
    ground: Option<Res<'w, super::level::WorldGround>>,
    mode: Option<Res<'w, State<Mode>>>,
}

/// What the HUD's actions change: the travel plan, the playback, the note,
/// the map and the pages.
#[derive(SystemParam)]
pub(crate) struct ActionWrites<'w> {
    plan: ResMut<'w, TravelPlan>,
    queue: Option<ResMut<'w, PlaybackQueue>>,
    note: ResMut<'w, HudNote>,
    no_room: ResMut<'w, NoRoomAt>,
    camp: ResMut<'w, CampPlan>,
    trip: ResMut<'w, CampTrip>,
    dusk: ResMut<'w, DuskHalt>,
    map_open: ResMut<'w, MapOpen>,
    journal: ResMut<'w, JournalOpen>,
    pylgrym: ResMut<'w, PylgrymOpen>,
    pack: ResMut<'w, PackOpen>,
    settings: ResMut<'w, SettingsOpen>,
    party: Option<ResMut<'w, PartyPageOpen>>,
}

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
        mut journal,
        mut pylgrym,
        mut pack,
        mut settings,
        mut party,
    } = writes;
    let is_3d = view.as_deref() == Some(&crate::View::ThreeD);
    let dropped_in = bubble.as_deref().is_some_and(|b| b.is_dropped_in());
    for action in actions.read() {
        let busy = queue.as_ref().is_some_and(|queue| queue.0.busy());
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
                let party_open = party.as_ref().is_some_and(|open| open.0.is_some());
                let none_open =
                    !journal.0 && !pylgrym.0 && pack.0.is_none() && !settings.0 && !party_open;
                let mode = mode.as_deref().map(State::get);
                let open = none_open && may_read(&game.0, mode, busy);
                match action {
                    HudAction::Journal => {
                        journal.set_if_neq(JournalOpen(open));
                    }
                    HudAction::Pylgrym => {
                        pylgrym.set_if_neq(PylgrymOpen(open));
                    }
                    HudAction::Pack => {
                        pack.set_if_neq(PackOpen(open.then_some(PackPage::Own)));
                    }
                    HudAction::Company
                    | HudAction::Camp
                    | HudAction::Evening
                    | HudAction::Captives
                    | HudAction::Dead => {
                        if let Some(party) = party.as_mut() {
                            let page = match action {
                                HudAction::Company => PartyPage::Company,
                                HudAction::Camp => PartyPage::Camp,
                                HudAction::Evening => PartyPage::Evening,
                                HudAction::Dead => PartyPage::Dead,
                                _ => PartyPage::Captives,
                            };
                            let any = open && page.of(&game.0).is_some();
                            party.set_if_neq(PartyPageOpen(any.then_some(page)));
                        }
                    }
                    // Its choices are the 3D view's alone.
                    _ => {
                        settings.set_if_neq(SettingsOpen(open && is_3d));
                    }
                }
                continue;
            }
            // The settings' own ([`crate::settings`]).
            HudAction::NarrowView | HudAction::WidenView | HudAction::Choose(_) => continue,
            // The 3D view's own.
            HudAction::Stargaze | HudAction::PassHour => continue,
            _ if busy => continue,
            HudAction::ToggleMap => {
                if is_3d {
                    if let Some(level) = level_actions.as_mut() {
                        if dropped_in {
                            level.write(LevelAction::PullOut);
                        } else {
                            level.write(LevelAction::DropIn);
                        }
                    } else {
                        map_open.0 = !map_open.0;
                    }
                } else {
                    map_open.0 = !map_open.0;
                }
                continue;
            }
            HudAction::Travel
                if trip.must_ask(&game.0)
                    && (selected.0.is_some() || !plan.0.is_empty() || game.0.journey.is_some()) =>
            {
                if let Some(party) = party.as_mut() {
                    party.0 = Some(PartyPage::PackFirst);
                }
                continue;
            }
            HudAction::PackFirst | HudAction::LeaveStanding | HudAction::ToCamp => {
                if let Some(party) = party.as_mut() {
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
                    if is_3d && dropped_in {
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
                    if is_3d && dropped_in {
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
fn close_pages(
    game: Res<GameWorld>,
    queue: Option<Res<PlaybackQueue>>,
    mode: Option<Res<State<Mode>>>,
    (mut journal, mut pylgrym): (ResMut<JournalOpen>, ResMut<PylgrymOpen>),
    mut pack: ResMut<PackOpen>,
    mut settings: ResMut<SettingsOpen>,
    mut party: ResMut<PartyPageOpen>,
) {
    let busy = queue.is_some_and(|queue| queue.0.busy());
    let free = may_read(&game.0, mode.as_deref().map(State::get), busy);
    if journal.0 && !free {
        journal.0 = false;
    }
    if pylgrym.0 && !free {
        pylgrym.0 = false;
    }
    if let Some(page) = party.0 {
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
/// leaguestones, a captive's luck, the dead, and who is paid, leaves or asks
/// to.
fn outcome_words(world: &VarifWorld, event: &Event) -> Option<String> {
    matches!(
        event,
        Event::RiteSpoken { .. }
            | Event::HauntEnded { .. }
            | Event::LitanyTaught { .. }
            | Event::WatchSet { .. }
            | Event::JobSet { .. }
            | Event::ActMinded { .. }
            | Event::Cooked { .. }
            | Event::Tended { .. }
            | Event::Scouted { .. }
            | Event::GoingChosen { .. }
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
    )
    .then(|| varif_core::text::event_line(world, event))
}

/// A refusal, or how a rite went, is shown until something is done.
pub(crate) fn note_outcomes(
    game: Res<GameWorld>,
    mut refused: MessageReader<CommandRefused>,
    mut events: MessageReader<CoreEvent>,
    mut note: ResMut<HudNote>,
    mut dusk: ResMut<DuskHalt>,
) {
    if !events.is_empty() {
        let mut words: Vec<String> = events
            .read()
            .filter_map(|event| outcome_words(&game.0, &event.0))
            .collect();
        if dusk.news && dusk.reached(game.0.world_time()) {
            dusk.news = false;
            words.push(DUSK_NOTE.to_string());
        }
        note.set_if_neq(HudNote((!words.is_empty()).then(|| words.join(" "))));
    }
    if let Some(CommandRefused(error)) = refused.read().last() {
        note.0 = Some(format!("Refused: {error}."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use varif_core::time_on_foot;

    fn place(world: &VarifWorld, key: &str) -> PlaceId {
        world.find_place(key).unwrap()
    }

    #[test]
    fn the_party_s_own_place_is_already_there() {
        let world = first_leg();
        assert_eq!(
            next_travel(&world, &mut Vec::new(), Some(world.party_at)),
            Err(TravelProblem::AlreadyThere)
        );
    }

    /// With places in a caravan, Travel goes the caravan's way, whatever is
    /// picked on the map.
    #[test]
    fn a_caravan_goes_its_own_way() {
        let mut world = first_leg();
        let falls = place(&world, "falls");
        world.travel_mode = varif_core::TravelMode::Caravan;
        world.ride = Some(varif_core::Ride {
            to: falls,
            fares: 1,
            guard: false,
            before: varif_core::TravelMode::OnFoot,
            waits_until: u64::MAX,
        });
        let next = world.next_caravan_stop().unwrap();
        for picked in [None, Some(place(&world, "atzhaim")), Some(world.party_at)] {
            let order = next_travel(&world, &mut Vec::new(), picked).unwrap();
            assert!(matches!(order, Command::Travel { to, .. } if to == next));
            world.clone().apply(order).unwrap();
        }
    }

    #[test]
    fn horse_travel_uses_horse_speed_for_the_remaining_leg() {
        let mut world = first_leg();
        world.travel_mode = varif_core::TravelMode::Horse;
        let falls = place(&world, "falls");
        let expected_leg = world.travel_mode.time_for(
            Terrain::Road,
            world.road_between(world.party_at, falls).unwrap().length,
        );
        let foot_leg = time_on_foot(world.road_between(world.party_at, falls).unwrap().length);
        assert!(expected_leg < foot_leg);
        let order = next_travel(&world, &mut Vec::new(), Some(falls)).unwrap();
        assert_eq!(
            order,
            Command::Travel {
                to: falls,
                time: expected_leg.min(LONGEST_ORDER),
            }
        );
    }

    #[test]
    fn a_far_place_is_reached_by_the_shortest_route_one_leg_at_a_time() {
        let world = first_leg();
        let atzhaim = place(&world, "atzhaim");
        let mut plan = Vec::new();
        let order = next_travel(&world, &mut plan, Some(atzhaim)).unwrap();
        let (falls, yhlgrym) = (place(&world, "falls"), place(&world, "yhlgrym"));
        assert_eq!(plan, vec![falls, yhlgrym, atzhaim]);
        assert_eq!(
            order,
            Command::Travel {
                to: falls,
                time: LONGEST_ORDER
            }
        );
    }

    #[test]
    fn a_journey_continues_to_its_own_end_for_no_longer_than_is_left() {
        let mut world = first_leg();
        let atzhaim = place(&world, "atzhaim");
        let falls = place(&world, "falls");
        let mut plan = Vec::new();
        let order = next_travel(&world, &mut plan, Some(atzhaim)).unwrap();
        world.apply(order).unwrap();
        let left = world.journey.unwrap().left();

        // With nothing picked, or a place further on, the party walks on.
        for picked in [None, Some(atzhaim)] {
            let order = next_travel(&world, &mut plan, picked).unwrap();
            assert_eq!(
                order,
                Command::Travel {
                    to: falls,
                    time: time_on_foot(left).min(LONGEST_ORDER)
                }
            );
        }
    }

    #[test]
    fn a_journey_turns_back_for_a_place_that_is_nearer_behind() {
        let mut world = first_leg();
        let (start, falls) = (world.party_at, place(&world, "falls"));
        let mut plan = Vec::new();
        let order = next_travel(&world, &mut plan, Some(falls)).unwrap();
        world.apply(order).unwrap();
        let walked = world.journey.unwrap().walked;
        let order = next_travel(&world, &mut plan, Some(start)).unwrap();
        assert_eq!(plan, vec![start]);
        assert_eq!(
            order,
            Command::Travel {
                to: start,
                time: time_on_foot(walked).min(LONGEST_ORDER)
            }
        );
        world.apply(order).unwrap();
        assert_eq!((world.journey, world.party_at), (None, start));
    }

    #[test]
    fn a_stop_reached_is_dropped_from_the_plan() {
        let mut world = first_leg();
        let atzhaim = place(&world, "atzhaim");
        let (falls, yhlgrym) = (place(&world, "falls"), place(&world, "yhlgrym"));
        let mut plan = vec![falls, yhlgrym, atzhaim];
        world.party_at = falls;
        let order = next_travel(&world, &mut plan, Some(atzhaim)).unwrap();
        assert_eq!(plan, vec![yhlgrym, atzhaim]);
        let length = world.road_between(falls, yhlgrym).unwrap().length;
        assert_eq!(
            order,
            Command::Travel {
                to: yhlgrym,
                time: time_on_foot(length).min(LONGEST_ORDER)
            }
        );
    }
}

/// The roadmap's done-when for step 17: the route walked from the HUD, and
/// the same history as the core gives the commands directly, as the CLI
/// applies them.
#[cfg(test)]
mod route {
    use super::*;
    use crate::game::playback::PlaybackPlugin;
    use crate::game::testing::first_leg;
    use crate::game::{GameLog, GamePlugin, InsertWorld};
    use varif_core::{CommandError, Event, ReplayEntry};

    /// Every event the app's world gave, in order.
    #[derive(Resource, Default)]
    struct Seen(Vec<Event>);

    fn record(mut incoming: MessageReader<CoreEvent>, mut seen: ResMut<Seen>) {
        seen.0.extend(incoming.read().map(|event| event.0.clone()));
    }

    fn route_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, GamePlugin, PlaybackPlugin, TravelPlugin))
            .init_resource::<Seen>()
            .add_systems(Update, record.after(GameSet::Command))
            .insert_world(first_leg());
        app.update();
        app
    }

    fn press(app: &mut App, action: HudAction) {
        app.world_mut().write_message(action);
        app.update();
    }

    fn refused(app: &App) -> Vec<CommandError> {
        let messages = app.world().resource::<Messages<CommandRefused>>();
        let mut cursor = messages.get_cursor();
        cursor
            .read(messages)
            .map(|refused| refused.0.clone())
            .collect()
    }

    fn world(app: &App) -> &VarifWorld {
        &app.world().resource::<GameWorld>().0
    }

    fn queue(app: &App) -> &PlaybackQueue {
        app.world().resource::<PlaybackQueue>()
    }

    #[test]
    fn sthepenhall_to_atzhaim_by_yhlgrym_matches_the_core() {
        let mut app = route_app();
        let atzhaim = world(&app).find_place("atzhaim").unwrap();
        let yhlgrym = world(&app).find_place("yhlgrym").unwrap();
        app.world_mut().resource_mut::<SelectedPlace>().0 = Some(atzhaim);

        let mut encounters = 0;
        for _ in 0..400 {
            let arrived = world(&app).party_at == atzhaim && world(&app).journey.is_none();
            if queue(&app).0.card().is_some() {
                encounters += 1;
                press(&mut app, HudAction::Continue);
            } else if queue(&app).0.busy() {
                press(&mut app, HudAction::Skip);
            } else if arrived {
                break;
            } else {
                press(&mut app, HudAction::Travel);
                if refused(&app).contains(&CommandError::TooTired) {
                    for action in [HudAction::MakeCamp, HudAction::Rest, HudAction::PackUp] {
                        press(&mut app, HudAction::Skip);
                        press(&mut app, action);
                        assert!(refused(&app).is_empty(), "{action:?}: {:?}", refused(&app));
                    }
                }
            }
        }
        assert_eq!(world(&app).party_at, atzhaim);
        assert!(world(&app).journey.is_none());

        let seen = &app.world().resource::<Seen>().0;
        // The way went through Yhlgrym, and the road met the party.
        assert!(seen
            .iter()
            .any(|event| matches!(event, Event::Arrived { at, .. } if *at == yhlgrym)));
        assert!(encounters > 0);

        // The CLI applies each command to the world in turn. The same
        // commands from the same start give the same events and world.
        let log = &app.world().resource::<GameLog>().0;
        let mut direct = log.start.clone();
        let mut direct_events = Vec::new();
        for entry in &log.entries {
            let ReplayEntry::Command(command) = entry else {
                panic!("turn-based play logs only commands");
            };
            direct_events.extend(direct.apply(command.clone()).unwrap());
        }
        assert_eq!(&direct_events, seen);
        assert!(&direct == world(&app));
    }

    /// A walk that would end in the dark stops at good ground before it, once:
    /// told to go on, the party goes on.
    #[test]
    fn the_party_stops_before_dark_once() {
        let mut world = first_leg();
        let gen = crate::render::view3d::ground::built_in_ground(world.game_seed());
        let to = world.find_place("falls").unwrap();
        world.hour = 12;
        let time = LONGEST_ORDER;
        let order = Command::Travel { to, time };
        let mut halt = DuskHalt::default();
        let cut = stop_before_dark(&world, Some(&gen), order.clone(), &mut halt);
        let Command::Travel { time: short, .. } = cut else {
            panic!("still a walk");
        };
        assert!(short < time);
        // Held up on the way, it still means to stop there.
        world.minute += 30;
        let again = stop_before_dark(&world, Some(&gen), order.clone(), &mut halt);
        let left = GameMinutes::new(short.minutes() - 30);
        assert_eq!(again, Command::Travel { to, time: left });
        // There, it goes on.
        let at = 12 * 60 + short.minutes();
        (world.hour, world.minute) = (at / 60, at % 60);
        let on = stop_before_dark(&world, Some(&gen), order.clone(), &mut halt);
        assert_eq!(on, order);
    }

    #[test]
    fn commands_wait_while_the_queue_plays() {
        let mut app = route_app();
        let atzhaim = world(&app).find_place("atzhaim").unwrap();
        app.world_mut().resource_mut::<SelectedPlace>().0 = Some(atzhaim);
        press(&mut app, HudAction::Travel);
        assert!(queue(&app).0.busy());
        let entries = app.world().resource::<GameLog>().0.entries.len();
        press(&mut app, HudAction::MakeCamp);
        assert_eq!(app.world().resource::<GameLog>().0.entries.len(), entries);
    }

    /// A refusal is noted and cleared by the next thing done; travel with
    /// nothing selected says how.
    #[test]
    fn a_refusal_is_noted_and_cleared_by_the_next_thing_done() {
        let mut app = route_app();
        press(&mut app, HudAction::Rest);
        let note = app.world().resource::<HudNote>().0.clone();
        assert!(note.is_some_and(|note| note.starts_with("Refused:")));
        press(&mut app, HudAction::ToggleClock);
        assert_eq!(app.world().resource::<HudNote>().0, None);

        // Travel with nothing selected says how.
        press(&mut app, HudAction::Travel);
        assert_eq!(
            app.world().resource::<HudNote>().0.as_deref(),
            Some(TravelProblem::NoDestination.note())
        );
    }
}
