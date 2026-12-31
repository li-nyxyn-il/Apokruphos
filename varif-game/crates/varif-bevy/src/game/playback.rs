//! The playback queue (design, "The sync layer" and "Road travel").
//!
//! A travel order resolves at once: the world is already at its end, and
//! its events arrive together. The view turns them into beats and plays
//! them in presentation time. Meanwhile it shows [`Shown`], not the world.
//! Commands wait until the queue is empty.

use std::collections::VecDeque;

use bevy::math::DVec2;
use bevy::prelude::*;
use varif_core::{
    Date, Distance, Event, GameMinutes, Journey, OffRoad, PlaceId, World as VarifWorld, WorldCell,
    MINUTES_PER_HOUR,
};

use super::commands::CoreEvent;
use super::world_res::{GameWorld, WorldGeneration};
use super::GameSet;

/// Real seconds a move takes per game hour of walking, and its bounds.
/// ASSUMPTION.
pub const SECONDS_PER_HOUR: f32 = 0.25;
pub const SHORTEST_MOVE: f32 = 0.3;
pub const LONGEST_MOVE: f32 = 3.0;

/// How long a whole journey plays when it is watched in the world: this
/// many seconds, and this many more for each second it plays on the map. A
/// day's walk of 8 hours takes about 15 seconds. PLACEHOLDER.
pub const WATCHED_AT_LEAST: f32 = 2.5;
pub const WATCHED_PER_SECOND: f32 = 6.2;

/// The share of a watched journey over which it gathers speed, and over which
/// it slows down again. PLACEHOLDER.
const WATCHED_RAMP: f32 = 0.12;

/// Minutes in a day.
const MINUTES_PER_DAY: u64 = 24 * MINUTES_PER_HOUR as u64;

/// A point on the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub date: Date,
    pub hour: u32,
    pub minute: u32,
}

impl Moment {
    /// The world's clock.
    pub fn of(world: &VarifWorld) -> Moment {
        Moment {
            date: world.date,
            hour: world.hour,
            minute: world.minute,
        }
    }

    /// Minutes from midnight on `base` to this moment.
    fn minutes_since(self, base: Date) -> u64 {
        u64::from(self.date.days_since(base)) * MINUTES_PER_DAY
            + u64::from(self.hour * MINUTES_PER_HOUR + self.minute)
    }

    /// The moment a fraction `t` of the way from this one to `to`, to the
    /// whole minute.
    pub fn lerp(self, to: Moment, t: f32) -> Moment {
        let base = self.date;
        let from = self.minutes_since(base);
        let span = to.minutes_since(base).saturating_sub(from);
        let at = from + (span as f64 * f64::from(t.clamp(0.0, 1.0))).round() as u64;
        let in_day = (at % MINUTES_PER_DAY) as u32;
        Moment {
            date: base.plus_days((at / MINUTES_PER_DAY) as u32),
            hour: in_day / MINUTES_PER_HOUR,
            minute: in_day % MINUTES_PER_HOUR,
        }
    }
}

/// Where the party is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// At a place.
    Place(PlaceId),
    /// On the road from `from` to `to`, `fraction` of the way along.
    Road {
        from: PlaceId,
        to: PlaceId,
        fraction: f32,
    },
    /// Off any road, in open country.
    Field(WorldCell),
}

/// What the view shows: where the party is and when it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub spot: Spot,
    pub moment: Moment,
}

impl Shown {
    /// The world as it is.
    pub fn of(world: &VarifWorld) -> Shown {
        Shown {
            spot: Spot::of(world.party_at, world.journey, world.off_road),
            moment: Moment::of(world),
        }
    }
}

impl Spot {
    /// Where someone at `place` is shown, or on the road or off it if they are.
    pub fn of(place: PlaceId, journey: Option<Journey>, off_road: Option<OffRoad>) -> Spot {
        match (journey, off_road) {
            (Some(journey), _) => Spot::Road {
                from: journey.from,
                to: journey.to,
                fraction: fraction(journey.walked, journey.length),
            },
            (None, Some(off)) => Spot::Field(off.cell),
            (None, None) => Spot::Place(place),
        }
    }
}

/// How far `part` is along `whole`, from 0 to 1.
fn fraction(part: Distance, whole: Distance) -> f32 {
    if whole.is_zero() {
        return 1.0;
    }
    (part.walk_minutes() as f32 / whole.walk_minutes() as f32).clamp(0.0, 1.0)
}

/// One step of playback.
#[derive(Clone, Debug, PartialEq)]
pub enum Beat {
    /// The party crosses open country in a straight line.
    Cross {
        from: WorldCell,
        to: WorldCell,
        until: Moment,
        seconds: f32,
    },
    /// The marker walks along a road from `start` to `end` (fractions of
    /// the road) while the clock runs to `until`.
    Move {
        from: PlaceId,
        to: PlaceId,
        start: f32,
        end: f32,
        until: Moment,
        seconds: f32,
    },
    /// Something met the party on the road. Waits for the player.
    Encounter { from: PlaceId, to: PlaceId },
    /// The party is at a place.
    At(PlaceId),
    /// Show the world as it is after the batch.
    Sync(Shown),
}

/// How long a move of `time` game minutes plays, in real seconds.
pub fn move_seconds(time: GameMinutes) -> f32 {
    let hours = time.minutes() as f32 / MINUTES_PER_HOUR as f32;
    (hours * SECONDS_PER_HOUR).clamp(SHORTEST_MOVE, LONGEST_MOVE)
}

/// The beats for one batch of events, with the world as it is after them.
/// The move comes before an encounter: the order stopped where it met it.
pub fn beats_for(world: &VarifWorld, events: &[Event]) -> Vec<Beat> {
    let mut moves = Vec::new();
    let mut encounters = Vec::new();
    let mut arrivals = Vec::new();
    let mut crossing = 0;
    for event in events {
        match *event {
            Event::Traveled {
                from,
                to,
                distance,
                left,
                time,
                on,
                hour,
                minute,
                ..
            } => {
                let length = world.road_between(from, to).map_or_else(
                    || Distance::from_walk_minutes(distance.walk_minutes() + left.walk_minutes()),
                    |road| road.length,
                );
                let walked = length.walk_minutes().saturating_sub(left.walk_minutes());
                let before = walked.saturating_sub(distance.walk_minutes());
                let end = fraction(Distance::from_walk_minutes(walked), length);
                let start = fraction(Distance::from_walk_minutes(before), length);
                moves.push(Beat::Move {
                    from,
                    to,
                    start,
                    end,
                    until: Moment {
                        date: on,
                        hour,
                        minute,
                    },
                    seconds: move_seconds(time),
                });
            }
            Event::CrossedCountry {
                from,
                to,
                time,
                on,
                hour,
                minute,
            } => {
                crossing += time.minutes();
                moves.push(Beat::Cross {
                    from,
                    to,
                    until: Moment {
                        date: on,
                        hour,
                        minute,
                    },
                    seconds: time.minutes() as f32,
                });
            }
            Event::RoadEncounter { from, to, .. } => {
                encounters.push(Beat::Encounter { from, to });
            }
            Event::Arrived { at, .. } | Event::EnteredBy { at, .. }
                if arrivals.last() != Some(&Beat::At(at)) =>
            {
                arrivals.push(Beat::At(at));
            }
            _ => {}
        }
    }
    if moves.is_empty() && encounters.is_empty() {
        return Vec::new();
    }
    // The stretches across country are one move with turns in it, so they
    // share its time by how long each takes.
    let whole = move_seconds(GameMinutes::new(crossing));
    for beat in &mut moves {
        if let Beat::Cross { seconds, .. } = beat {
            *seconds *= whole / crossing.max(1) as f32;
        }
    }
    moves
        .into_iter()
        .chain(encounters)
        .chain(arrivals)
        .chain([Beat::Sync(Shown::of(world))])
        .collect()
}

/// The queue of beats, and what it shows.
#[derive(Clone, Debug)]
pub struct Playback {
    beats: VecDeque<Beat>,
    /// Seconds into the move at the front.
    elapsed: f32,
    /// The moment the move at the front began from.
    began: Option<Moment>,
    /// How long the beats up to the next card play in all, and how much of
    /// that is done.
    whole: f32,
    done: f32,
    /// Where on the ground the party is, in cells, while it crosses country:
    /// between the whole cells [`Playback::shown`] has.
    between: Option<DVec2>,
    pub shown: Shown,
}

impl Playback {
    /// Nothing to play; showing the world.
    pub fn new(world: &VarifWorld) -> Playback {
        Playback {
            beats: VecDeque::new(),
            elapsed: 0.0,
            began: None,
            whole: 0.0,
            done: 0.0,
            between: None,
            shown: Shown::of(world),
        }
    }

    /// Adds beats to the end of the queue.
    pub fn push(&mut self, beats: impl IntoIterator<Item = Beat>) {
        self.beats.extend(beats);
        self.measure();
    }

    /// Something is still to play, so commands wait.
    pub fn busy(&self) -> bool {
        !self.beats.is_empty()
    }

    /// The encounter waiting for the player, if the queue is stopped at one.
    pub fn card(&self) -> Option<(PlaceId, PlaceId)> {
        match self.beats.front() {
            Some(Beat::Encounter { from, to }) => Some((*from, *to)),
            _ => None,
        }
    }

    /// Plays `seconds` of the queue.
    pub fn tick(&mut self, seconds: f32) {
        let mut left = seconds.max(0.0);
        self.done = (self.done + left).min(self.whole);
        while let Some(beat) = self.beats.front().cloned() {
            match beat {
                Beat::Encounter { .. } => return,
                Beat::Move {
                    from,
                    to,
                    start,
                    end,
                    until,
                    seconds,
                } => {
                    let began = *self.began.get_or_insert(self.shown.moment);
                    self.elapsed += left;
                    let t = if seconds > 0.0 {
                        (self.elapsed / seconds).min(1.0)
                    } else {
                        1.0
                    };
                    self.shown = Shown {
                        spot: Spot::Road {
                            from,
                            to,
                            fraction: start + (end - start) * t,
                        },
                        moment: began.lerp(until, t),
                    };
                    if t < 1.0 {
                        return;
                    }
                    left = self.elapsed - seconds;
                    self.finish_front();
                }
                Beat::Cross {
                    from,
                    to,
                    until,
                    seconds,
                } => {
                    let began = *self.began.get_or_insert(self.shown.moment);
                    self.elapsed += left;
                    let t = if seconds > 0.0 {
                        (self.elapsed / seconds).min(1.0)
                    } else {
                        1.0
                    };
                    let point = |cell: WorldCell| DVec2::new(cell.x.into(), cell.y.into());
                    let at = point(from).lerp(point(to), f64::from(t));
                    self.between = Some(at);
                    let cell = at.round().as_ivec2();
                    self.shown = Shown {
                        spot: Spot::Field(WorldCell::new(cell.x, cell.y)),
                        moment: began.lerp(until, t),
                    };
                    if t < 1.0 {
                        return;
                    }
                    left = self.elapsed - seconds;
                    self.finish_front();
                }
                Beat::At(place) => {
                    self.shown.spot = Spot::Place(place);
                    self.finish_front();
                }
                Beat::Sync(shown) => {
                    self.shown = shown;
                    self.finish_front();
                }
            }
        }
    }

    /// Counts what is left to play up to the next card.
    fn measure(&mut self) {
        let left = self
            .beats
            .iter()
            .take_while(|beat| !matches!(beat, Beat::Encounter { .. }))
            .map(|beat| match beat {
                Beat::Move { seconds, .. } | Beat::Cross { seconds, .. } => *seconds,
                _ => 0.0,
            })
            .sum::<f32>();
        self.whole = left;
        self.done = self.elapsed;
    }

    /// Where on the ground the party is shown, in cells, while it crosses
    /// country.
    pub fn between(&self) -> Option<DVec2> {
        self.between
    }

    /// How much slower than on the map the party goes now when it is watched
    /// in the world ([`WATCHED_PER_SECOND`]). It sets off and comes to a stop
    /// gently.
    pub fn watched_pace(&self) -> f32 {
        if self.whole <= 0.0 {
            return 1.0;
        }
        let share = (self.done / self.whole).clamp(0.0, 1.0);
        let ramp = (share.min(1.0 - share) / WATCHED_RAMP).min(1.0).sqrt();
        // The two ramps take twice as long as the same way at full speed.
        let even = self.whole / (WATCHED_AT_LEAST + self.whole * WATCHED_PER_SECOND);
        even * (1.0 + 2.0 * WATCHED_RAMP) * ramp.max(0.06)
    }

    fn finish_front(&mut self) {
        self.beats.pop_front();
        self.elapsed = 0.0;
        self.began = None;
        self.between = None;
    }

    /// The player read the encounter card.
    pub fn continue_after_card(&mut self) {
        if self.card().is_some() {
            self.finish_front();
            self.measure();
        }
    }

    /// Plays everything at once, the cards too: a fight has begun where the
    /// party stands ([`super::skirmish`]).
    pub fn settle(&mut self) {
        while self.busy() {
            self.continue_after_card();
            self.skip();
        }
    }

    /// Plays everything at once, up to an encounter card.
    pub fn skip(&mut self) {
        while self.busy() && self.card().is_none() {
            self.tick(f32::INFINITY);
        }
    }
}

/// The playback queue of the running game.
#[derive(Resource, Clone, Debug)]
pub struct PlaybackQueue(pub Playback);

/// Puts the world's events on the queue and plays it.
pub struct PlaybackPlugin;

impl Plugin for PlaybackPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (fresh_queue, queue_events)
                .chain()
                .in_set(GameSet::Sync)
                .run_if(resource_exists::<GameWorld>),
        )
        .add_systems(
            Update,
            play.in_set(GameSet::Presentation)
                .run_if(resource_exists::<GameWorld>)
                .run_if(resource_exists::<PlaybackQueue>),
        );
    }
}

/// A new, empty queue for each world loaded.
fn fresh_queue(
    mut commands: Commands,
    game: Res<GameWorld>,
    generation: Res<WorldGeneration>,
    queue: Option<Res<PlaybackQueue>>,
    mut made_for: Local<Option<u32>>,
) {
    if queue.is_none() || *made_for != Some(generation.0) {
        commands.insert_resource(PlaybackQueue(Playback::new(&game.0)));
        *made_for = Some(generation.0);
    }
}

/// This frame's events become beats. While dropped into a ground [`ActiveBubble`],
/// road steps advance live on the ground rather than playing strategy-map
/// `Beat::Move` tweens (encounters still open their card).
pub(crate) fn queue_events(
    game: Res<GameWorld>,
    bubble: Option<Res<super::level::ActiveBubble>>,
    mut incoming: MessageReader<CoreEvent>,
    queue: Option<ResMut<PlaybackQueue>>,
) {
    let events: Vec<Event> = incoming.read().map(|event| event.0.clone()).collect();
    if let (Some(mut queue), false) = (queue, events.is_empty()) {
        let dropped_in = bubble.as_deref().is_some_and(|b| b.is_dropped_in());
        let beats = if dropped_in {
            let encounters: Vec<Beat> = events
                .iter()
                .filter_map(|event| match *event {
                    Event::RoadEncounter { from, to, .. } => Some(Beat::Encounter { from, to }),
                    _ => None,
                })
                .collect();
            if encounters.is_empty() {
                Vec::new()
            } else {
                encounters
                    .into_iter()
                    .chain([Beat::Sync(Shown::of(&game.0))])
                    .collect()
            }
        } else {
            beats_for(&game.0, &events)
        };
        if !beats.is_empty() {
            queue.0.push(beats);
        } else if !queue.0.busy() {
            let now = Shown::of(&game.0);
            if queue.0.shown != now {
                queue.0.shown = now;
            }
        }
    }
}

/// Plays the frame's seconds. With nothing to play, the view shows the
/// world as it is.
pub(crate) fn play(
    time: Res<Time>,
    game: Res<GameWorld>,
    mut queue: ResMut<PlaybackQueue>,
    watching: Option<Res<super::travel::Watching>>,
) {
    if queue.0.busy() {
        let watched = watching.is_some_and(|w| w.wanted && w.under_way);
        let pace = if watched { queue.0.watched_pace() } else { 1.0 };
        queue.0.tick(time.delta_secs() * pace);
    }
    if !queue.0.busy() {
        let now = Shown::of(&game.0);
        if queue.0.shown != now {
            queue.0.shown = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use varif_core::Command;

    fn at(date: Date, hour: u32, minute: u32) -> Moment {
        Moment { date, hour, minute }
    }

    /// The neighbour of the start with the longest road, and that road's
    /// length.
    fn long_road(world: &VarifWorld) -> (PlaceId, Distance) {
        world
            .neighbours(world.party_at)
            .into_iter()
            .map(|(place, road)| (place, road.length))
            .max_by_key(|(_, length)| *length)
            .unwrap()
    }

    /// No encounters on any road: a hostile one would open a fight (combat
    /// C5), and these tests are about the walk.
    fn calm_roads(world: &mut VarifWorld) {
        for road in &mut world.roads {
            road.encounter_chance = 0;
        }
    }

    fn travel(world: &mut VarifWorld, to: PlaceId, hours: u32) -> Vec<Event> {
        world
            .apply(Command::Travel {
                to,
                time: GameMinutes::from_hours(hours),
            })
            .unwrap()
    }

    #[test]
    fn the_clock_runs_across_midnight() {
        let day = first_leg().date;
        let late = at(day, 22, 0);
        let early = at(day.next_day(), 2, 0);
        assert_eq!(late.lerp(early, 0.5), at(day.next_day(), 0, 0));
        assert_eq!(late.lerp(early, 0.0), late);
        assert_eq!(late.lerp(early, 1.0), early);
        assert_eq!(late.lerp(early, 0.25), at(day, 23, 0));
    }

    /// The start is shown at the party's place and the world's hour; an
    /// hour on the road is then a move, then the world.
    #[test]
    fn an_hour_on_the_road_is_a_move_then_the_world() {
        let mut world = first_leg();
        let from = world.party_at;
        let shown = Shown::of(&world);
        assert_eq!(shown.spot, Spot::Place(from));
        assert_eq!(shown.moment, Moment::of(&world));
        let (to, length) = long_road(&world);
        let events = travel(&mut world, to, 1);
        let beats = beats_for(&world, &events);

        let walked = world.journey.unwrap().walked;
        let end = walked.walk_minutes() as f32 / length.walk_minutes() as f32;
        assert_eq!(
            beats[0],
            Beat::Move {
                from,
                to,
                start: 0.0,
                end,
                until: Moment::of(&world),
                seconds: SHORTEST_MOVE,
            }
        );
        // With this seed the road meets the party in its first hour.
        let met = events
            .iter()
            .any(|event| matches!(event, Event::RoadEncounter { .. }));
        assert_eq!(beats[1] == (Beat::Encounter { from, to }), met);
        assert_eq!(beats.last(), Some(&Beat::Sync(Shown::of(&world))));
        assert_eq!(beats.len(), if met { 3 } else { 2 });
        assert_eq!(
            Shown::of(&world).spot,
            Spot::Road {
                from,
                to,
                fraction: end
            }
        );
    }

    #[test]
    fn a_second_order_starts_where_the_first_stopped() {
        let mut world = first_leg();
        calm_roads(&mut world);
        let (to, _) = long_road(&world);
        travel(&mut world, to, 1);
        let Spot::Road {
            fraction: before, ..
        } = Shown::of(&world).spot
        else {
            panic!("on the road");
        };
        let events = travel(&mut world, to, 2);
        let Beat::Move { start, end, .. } = beats_for(&world, &events)[0] else {
            panic!("a move first");
        };
        assert!((start - before).abs() < 1e-6);
        assert!(end > start);
    }

    #[test]
    fn arriving_ends_the_move_at_the_place() {
        let mut world = first_leg();
        calm_roads(&mut world);
        let (to, _) = long_road(&world);
        // Eight hours an order, rested between them, until the last one
        // arrives.
        let events = loop {
            for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
                sheet.fatigue = varif_core::BASE_FATIGUE;
            }
            let events = travel(&mut world, to, 8);
            if world.journey.is_none() {
                break events;
            }
        };
        let beats = beats_for(&world, &events);
        assert!(matches!(beats[0], Beat::Move { end, .. } if end == 1.0));
        assert_eq!(beats[1], Beat::At(to));
        assert_eq!(beats.last(), Some(&Beat::Sync(Shown::of(&world))));
    }

    #[test]
    fn an_encounter_waits_until_after_the_move() {
        let mut world = first_leg();
        let from = world.party_at;
        let (to, _) = long_road(&world);
        let mut events = travel(&mut world, to, 1);
        events.retain(|event| !matches!(event, Event::RoadEncounter { .. }));
        // The core reports the encounter before the order's walk.
        let on = world.date;
        events.insert(1, Event::RoadEncounter { from, to, on });
        let beats = beats_for(&world, &events);
        assert!(matches!(beats[0], Beat::Move { .. }));
        assert_eq!(beats[1], Beat::Encounter { from, to });
        assert!(matches!(beats[2], Beat::Sync(_)));
    }

    #[test]
    fn a_move_lasts_a_quarter_second_an_hour_within_bounds() {
        assert_eq!(move_seconds(GameMinutes::from_hours(1)), SHORTEST_MOVE);
        assert_eq!(move_seconds(GameMinutes::from_hours(8)), 2.0);
        assert_eq!(move_seconds(GameMinutes::from_hours(40)), LONGEST_MOVE);
    }

    /// A playback of one move of a second from fraction 0.2 to 0.6, two
    /// hours on the clock, then a sync.
    fn one_move() -> (Playback, Shown) {
        let world = first_leg();
        let mut playback = Playback::new(&world);
        let from = world.party_at;
        let (to, _) = long_road(&world);
        let start = Moment::of(&world);
        let until = start.lerp(at(start.date, start.hour + 2, start.minute), 1.0);
        let last = Shown {
            spot: Spot::Road {
                from,
                to,
                fraction: 0.6,
            },
            moment: until,
        };
        playback.push([
            Beat::Move {
                from,
                to,
                start: 0.2,
                end: 0.6,
                until,
                seconds: 1.0,
            },
            Beat::Sync(last),
        ]);
        (playback, last)
    }

    #[test]
    fn a_move_plays_over_its_seconds() {
        let (mut playback, last) = one_move();
        let start = playback.shown.moment;
        assert!(playback.busy());

        playback.tick(0.5);
        let Spot::Road { fraction, .. } = playback.shown.spot else {
            panic!("on the road");
        };
        assert!((fraction - 0.4).abs() < 1e-6);
        assert_eq!(playback.shown.moment, start.lerp(last.moment, 0.5));
        assert!(playback.busy());

        playback.tick(0.6);
        assert_eq!(playback.shown, last);
        assert!(!playback.busy());
    }

    #[test]
    fn an_encounter_card_holds_the_queue_until_the_player_continues() {
        let (mut playback, last) = one_move();
        let Spot::Road { from, to, .. } = last.spot else {
            unreachable!()
        };
        let sync = playback.beats.pop_back().unwrap();
        playback.push([Beat::Encounter { from, to }, sync]);

        playback.tick(5.0);
        assert_eq!(playback.card(), Some((from, to)));
        playback.tick(5.0);
        assert_eq!(playback.card(), Some((from, to)));
        assert!(playback.busy());

        playback.continue_after_card();
        playback.tick(0.0);
        assert_eq!(playback.card(), None);
        assert_eq!(playback.shown, last);
        assert!(!playback.busy());
    }

    #[test]
    fn skip_jumps_to_the_end_but_stops_at_a_card() {
        let (mut playback, last) = one_move();
        playback.skip();
        assert_eq!(playback.shown, last);
        assert!(!playback.busy());

        let (mut playback, last) = one_move();
        let Spot::Road { from, to, .. } = last.spot else {
            unreachable!()
        };
        let sync = playback.beats.pop_back().unwrap();
        playback.push([Beat::Encounter { from, to }, sync]);
        playback.skip();
        assert_eq!(playback.card(), Some((from, to)));
        assert_eq!(playback.shown.spot, last.spot);
        playback.continue_after_card();
        playback.skip();
        assert_eq!(playback.shown, last);
        assert!(!playback.busy());
    }

    #[test]
    fn non_travel_events_produce_no_beats_and_do_not_make_the_queue_busy() {
        let mut world = first_leg();
        let moved = world.apply(Command::MoveTo { cell: (6, 4) }).unwrap();
        assert!(!moved.is_empty());
        assert!(beats_for(&world, &moved).is_empty());

        let switched = world
            .apply(Command::SetTimeMode {
                mode: varif_core::TimeMode::RealTime,
            })
            .unwrap();
        assert!(!switched.is_empty());
        assert!(beats_for(&world, &switched).is_empty());

        let waited = world.apply(Command::Wait { hours: 1 }).unwrap();
        assert!(!waited.is_empty());
        assert!(beats_for(&world, &waited).is_empty());
    }

    /// The stretches of a way across country share one move's time, the party
    /// is shown between whole cells, and watched in the world it takes its
    /// time, setting off and stopping gently.
    #[test]
    fn crossing_country_is_one_smooth_move() {
        let world = first_leg();
        let from = Moment::of(&world);
        let cells = [(0, 0), (4800, 0), (4800, 2400)].map(|(x, y)| WorldCell::new(x, y));
        let crossed = |i: usize, minutes: u32, hour: u32| Event::CrossedCountry {
            from: cells[i],
            to: cells[i + 1],
            time: GameMinutes::new(minutes),
            on: from.date.plus_days(1),
            hour,
            minute: 0,
        };
        let beats = beats_for(&world, &[crossed(0, 240, 4), crossed(1, 120, 6)]);
        let seconds = |beat: &Beat| match beat {
            Beat::Cross { seconds, .. } => *seconds,
            beat => panic!("{beat:?}"),
        };
        let parts: Vec<f32> = beats.iter().take(2).map(seconds).collect();
        let whole = move_seconds(GameMinutes::new(360));
        assert!((parts[0] + parts[1] - whole).abs() < 1e-3, "{parts:?}");
        assert!((parts[0] - 2.0 * parts[1]).abs() < 1e-3, "{parts:?}");

        let mut playback = Playback::new(&world);
        playback.push(beats);
        playback.tick(parts[0] / 2.0);
        assert_eq!(playback.between(), Some(DVec2::new(2400.0, 0.0)));
        assert_eq!(playback.shown.spot, Spot::Field(WorldCell::new(2400, 0)));

        let mut playback = Playback::new(&world);
        playback.push(beats_for(&world, &[crossed(0, 240, 4), crossed(1, 120, 6)]));
        let (mut watched, mut paces) = (0.0, Vec::new());
        while playback.busy() {
            let pace = playback.watched_pace();
            paces.push(pace);
            playback.tick(pace / 60.0);
            watched += 1.0 / 60.0;
            assert!(watched < 60.0);
        }
        let meant = WATCHED_AT_LEAST + whole * WATCHED_PER_SECOND;
        assert!(
            (watched - meant).abs() < meant * 0.15,
            "{watched} s, not {meant}"
        );
        let fastest = paces.iter().copied().fold(0.0, f32::max);
        assert!(paces[0] < fastest * 0.2 && paces[paces.len() - 2] < fastest * 0.5);
    }
}
