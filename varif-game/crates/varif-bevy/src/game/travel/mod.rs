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

use super::auto_walk::{AutoWalk, Goal};
use super::camp_plan::{follow_the_outline, CampPlan};
use super::camp_trip::{self, CampTrip};
use super::commands::{CommandRefused, CoreEvent, GameCommand};
use super::level::LevelAction;
use super::marks::{self, Pin, SelectedPin};
use super::mode::Mode;
use super::playback::PlaybackQueue;
use super::world_res::GameWorld;
use super::GameSet;
use crate::settings::{AudioChoice, GraphicsChoice};

mod actions;
pub(crate) use actions::*;

/// The roadmap's done-when for step 17: the route walked from the HUD, and
/// the same history as the core gives the commands directly, as the CLI
/// applies them.
#[cfg(test)]
mod route;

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
    /// Set out for what is picked on the map, and watch it on the map.
    Travel,
    /// Set out for it, and watch the way go by in the world ([`Watching`]).
    Watch,
    /// Walk there on the ground, step by step, by itself, or stop
    /// ([`super::auto_walk`]).
    AutoWalk,
    /// Set how fast that is, and Shift ([`crate::settings::WALK_PACE`]).
    SlowerWalk,
    FasterWalk,
    /// Keep the point picked on the map as a mark on it.
    KeepMark,
    /// Rub the picked mark off the map.
    RubOut,
    /// Look for a point in the world to mark, or stop looking
    /// ([`Sighting`]).
    Sight,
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
    /// In a town, look at the map instead, or back at the town. In the 3D
    /// view, take out the map the party carries, or put it away.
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
    /// Change a volume or mute, on the settings page.
    Audio(AudioChoice),
    /// Fights go in real time, or by rounds.
    FightsLive(bool),
}

/// True while the player looks at the map: from inside a town in the 2D view,
/// which closes it when the party leaves the place, or held in their hands
/// anywhere on the ground in the 3D view.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapOpen(pub bool);

/// Whether the party is watched on its way in the world and not on the map
/// ([`crate::render::view3d::time_lapse`]).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Watching {
    /// The player asked for it the last time they set out, or since.
    pub wanted: bool,
    /// The party has left the ground to travel and has yet to stand on it
    /// again.
    pub under_way: bool,
}

/// True while the player looks for a point in the world to mark on the map
/// ([`crate::render::view3d::sighting`]).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sighting(pub bool);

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

/// Whether one of those pages may be open: the game is on, nobody is talking,
/// and nothing is playing out. A fight in real time waits while one is
/// ([`super::skirmish`]); one by rounds has the screen to itself.
pub(super) fn may_read(world: &VarifWorld, mode: Option<&Mode>, busy: bool) -> bool {
    let fighting = world.fight_goes_on_live();
    (!busy || fighting)
        && world.conversation.is_none()
        && (world.fight.is_none() || fighting)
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
            TravelProblem::NoDestination => "Tap a point on the map to travel there.",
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
    pub(super) fn reached(&self, now: WorldTime) -> bool {
        self.at
            .is_some_and(|at| at.date == now.date && now.minute >= at.minute)
    }
}

/// What the HUD says to a party with no map to look at. PLACEHOLDER words.
pub const NO_MAP_NOTE: &str = "Need a map";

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
            .init_resource::<SelectedPin>()
            .init_resource::<Watching>()
            .init_resource::<Sighting>()
            .init_resource::<AutoWalk>()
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
                    marks::let_go_of_the_pin,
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
    pin: ResMut<'w, SelectedPin>,
    watching: ResMut<'w, Watching>,
    sighting: ResMut<'w, Sighting>,
    auto: ResMut<'w, AutoWalk>,
    generation: Option<Res<'w, super::world_res::WorldGeneration>>,
    pages: Pages<'w>,
}

/// The pages the HUD opens, one at a time.
#[derive(SystemParam)]
pub(crate) struct Pages<'w> {
    journal: ResMut<'w, JournalOpen>,
    pylgrym: ResMut<'w, PylgrymOpen>,
    pack: ResMut<'w, PackOpen>,
    settings: ResMut<'w, SettingsOpen>,
    party: Option<ResMut<'w, PartyPageOpen>>,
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
mod tests;
