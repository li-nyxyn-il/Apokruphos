//! NPC trips that replan lazily when a crossing changes.
//!
//! Design ("NPC travel", Casimir, 1 Dec 2026): a route records the crossings
//! it uses. When a crossing's state changes, nothing is recomputed at once.
//! The next time an NPC's position is needed, the core sees the change and
//! replans from where the NPC was at that moment. The moment is known
//! exactly, so the result is deterministic.
//!
//! Here a position is a pure function of the NPC's schedule, the world's
//! crossing log and the minute asked about: [`World::npc_position_at`].
//! With nothing in the log that touches a trip, the schedule decides alone.
//!
//! A travel span is planned when it starts. If a crossing on the leg is
//! closed to their travel mode then, the NPC takes the shortest other way by road from
//! the start. A crossing closing ahead of them mid-trip replans from where
//! they were at that minute: back or on to the nearer open end of the road,
//! then the shortest open way by road, in their travel mode. With no open way they
//! wait where they are (ASSUMPTION) until a change opens one. A crossing
//! that opens again does not change a trip under way. A replanned trip runs
//! past its span until it arrives; travel spans that start before then are
//! skipped, and the NPC waits where they arrived until the span they are in
//! ends, unless it puts them there already. Then the schedule decides again.
//!
//! A dismissed follower travels home the same way (step 12a): from where
//! they were dismissed to where their schedule put them then, replanning on
//! crossing changes, in their own travel mode. Home, they wait until a span
//! of their schedule begins there, then follow it again.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::crossing::Crossing;
use crate::ids::{PersonId, PlaceId, SiteId};
use crate::schedule::RoadLeg;
use crate::units::{Distance, GameMinutes, Terrain, TravelMode};
use crate::world::{Homeward, Person, World};

/// Where an NPC is at one minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcPosition {
    /// At a place, and at a site inside it when they are at one.
    At {
        place: PlaceId,
        site: Option<SiteId>,
    },
    /// On the road from `from` toward `to`, `along` from `from`.
    OnRoad {
        from: PlaceId,
        to: PlaceId,
        along: Distance,
    },
}

impl NpcPosition {
    /// The place and site, or `None` on the road.
    pub fn site(self) -> Option<(PlaceId, Option<SiteId>)> {
        match self {
            NpcPosition::At { place, site } => Some((place, site)),
            NpcPosition::OnRoad { .. } => None,
        }
    }
}

/// A stretch of one road, walked from `from` toward `to`, between two
/// distances along it measured from `from`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stretch {
    from: PlaceId,
    to: PlaceId,
    start: Distance,
    end: Distance,
}

impl Stretch {
    fn length(self) -> Distance {
        self.end - self.start
    }
}

/// How a trip goes from some minute on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Plan {
    /// As the schedule has it: along the leg, evenly from `start` to `end`.
    Schedule {
        leg: RoadLeg,
        length: Distance,
        start: u64,
        end: u64,
    },
    /// In `mode` from `since`, stretch by stretch, to `dest`.
    Walk {
        since: u64,
        stretches: Vec<Stretch>,
        dest: PlaceId,
        mode: TravelMode,
    },
    /// Waiting where they were, with no open way.
    Waiting { at: NpcPosition },
}

impl Plan {
    fn position(&self, minute: u64) -> NpcPosition {
        match self {
            Plan::Schedule {
                leg,
                length,
                start,
                end,
            } => {
                if minute >= *end {
                    return NpcPosition::At {
                        place: leg.to,
                        site: None,
                    };
                }
                let elapsed = minute.saturating_sub(*start);
                let along = u64::from(length.walk_minutes()) * elapsed / (end - start);
                NpcPosition::OnRoad {
                    from: leg.from,
                    to: leg.to,
                    along: Distance::from_walk_minutes(along as u32),
                }
            }
            Plan::Walk {
                since,
                stretches,
                dest,
                mode,
            } => {
                let mut walked = walked_since(*since, minute, *mode);
                for stretch in stretches {
                    if walked < stretch.length() {
                        return NpcPosition::OnRoad {
                            from: stretch.from,
                            to: stretch.to,
                            along: stretch.start + walked,
                        };
                    }
                    walked = walked - stretch.length();
                }
                NpcPosition::At {
                    place: *dest,
                    site: None,
                }
            }
            Plan::Waiting { at } => *at,
        }
    }

    /// The minute they arrive, or `None` while they wait.
    fn arrival(&self) -> Option<u64> {
        match self {
            Plan::Schedule { end, .. } => Some(*end),
            Plan::Walk {
                since,
                stretches,
                mode,
                ..
            } => {
                let total = stretches
                    .iter()
                    .fold(Distance::ZERO, |sum, stretch| sum + stretch.length());
                Some(since + u64::from(mode.time_for(Terrain::Road, total).minutes()))
            }
            Plan::Waiting { .. } => None,
        }
    }

    /// The stretches still ahead at `minute`, the first cut at where they
    /// are. Nothing while waiting.
    fn ahead(&self, minute: u64) -> Vec<Stretch> {
        match self {
            Plan::Schedule { leg, length, .. } => match self.position(minute) {
                NpcPosition::OnRoad { along, .. } => vec![Stretch {
                    from: leg.from,
                    to: leg.to,
                    start: along,
                    end: *length,
                }],
                NpcPosition::At { .. } => vec![],
            },
            Plan::Walk {
                since,
                stretches,
                mode,
                ..
            } => {
                let mut walked = walked_since(*since, minute, *mode);
                let mut left = Vec::new();
                for stretch in stretches {
                    if walked >= stretch.length() && left.is_empty() {
                        walked = walked - stretch.length();
                        continue;
                    }
                    let mut stretch = *stretch;
                    if left.is_empty() {
                        stretch.start += walked;
                    }
                    left.push(stretch);
                }
                left
            }
            Plan::Waiting { .. } => vec![],
        }
    }
}

/// How far an NPC travels by road in `mode` from `since` to `minute`.
fn walked_since(since: u64, minute: u64, mode: TravelMode) -> Distance {
    let minutes = minute.saturating_sub(since).min(u64::from(u32::MAX)) as u32;
    mode.distance_in(Terrain::Road, GameMinutes::new(minutes))
}

/// What one travel span came to, crossing changes and all.
struct Trip {
    plan: Plan,
    dest: PlaceId,
    /// A crossing change altered it.
    changed: bool,
}

impl World {
    /// Minutes from minute 0 of year 0 to now: the one minute count the
    /// rules use (carcasses spoil by it, quest dates are read against it).
    pub fn absolute_minute(&self) -> u64 {
        self.absolute_hour() * 60 + u64::from(self.minute)
    }

    /// Where the person `id` is now. See [`World::npc_position_at`].
    pub fn npc_position(&self, id: PersonId) -> Option<NpcPosition> {
        self.npc_position_at(id, self.absolute_minute())
    }

    /// Where the person `id` is at `minute` (counted from minute 0 of year
    /// 0): with the party, on the way home after being dismissed, at a stay,
    /// on a trip a crossing changed, or where their schedule puts them, to
    /// the minute along a road. `None` for an unknown person.
    pub fn npc_position_at(&self, id: PersonId, minute: u64) -> Option<NpcPosition> {
        let person = self.person(id)?;
        if person.in_party {
            return Some(NpcPosition::At {
                place: person.at,
                site: person.site,
            });
        }
        if person.sold.is_some() {
            return None;
        }
        if person.captive.is_some() {
            return Some(NpcPosition::At {
                place: self.party_at,
                site: self.party_site,
            });
        }
        if let Some(position) = self.homeward_position(person, minute) {
            return Some(position);
        }
        if let Some(stay) = person.stay {
            if minute / 60 < stay.until_hour {
                return Some(NpcPosition::At {
                    place: stay.place,
                    site: stay.site,
                });
            }
        }
        if let Some(position) = self.detour_position(person, minute) {
            return Some(position);
        }
        let Some(progress) = person.schedule.at_with_progress(minute / 60) else {
            return Some(NpcPosition::At {
                place: person.at,
                site: person.site,
            });
        };
        let whereabouts = progress.whereabouts;
        match whereabouts.on_the_road {
            None => Some(NpcPosition::At {
                place: whereabouts.place,
                site: whereabouts.site,
            }),
            Some(leg) => {
                let start = (minute / 60 - u64::from(progress.hours_in)) * 60;
                let end = start + u64::from(progress.hours) * 60;
                let length = self.road_between(leg.from, leg.to)?.length;
                let plan = Plan::Schedule {
                    leg,
                    length,
                    start,
                    end,
                };
                Some(plan.position(minute))
            }
        }
    }

    /// Where crossing changes have put `person` at `minute`, when that is
    /// not where their schedule alone would. `None` when no change touched a
    /// trip of theirs that still decides where they are.
    pub(crate) fn detour_position(&self, person: &Person, minute: u64) -> Option<NpcPosition> {
        let first_change = self.crossing_log.first()?.minute;
        if first_change > minute {
            return None;
        }
        let schedule = &person.schedule;
        let cycle = schedule.cycle_hours();
        let longest = schedule
            .spans
            .iter()
            .filter(|span| span.whereabouts.on_the_road.is_some())
            .map(|span| u64::from(span.hours))
            .max()?;
        if cycle == 0 {
            return None;
        }
        // Fast path: if no scheduled road leg of this NPC has any crossing
        // that is closed now or touched by `crossing_log`, the schedule can
        // never detour.
        let touches_schedule = schedule.spans.iter().any(|span| {
            let Some(leg) = span.whereabouts.on_the_road else {
                return false;
            };
            self.crossings_on(leg.from, leg.to).any(|c| {
                !c.open_to(person.travel_mode)
                    || self.crossing_log.iter().any(|chg| chg.crossing == c.key)
            })
        });
        if !touches_schedule {
            return None;
        }
        // Only a trip under way at a change, or started after one, can have
        // been changed.
        let from_hour = (first_change / 60).saturating_sub(longest);
        let now_hour = minute / 60;
        let mut busy: Option<(u64, Trip)> = None;
        let mut current = None;
        let mut hour = from_hour - from_hour % cycle;
        'cycles: loop {
            for span in &schedule.spans {
                if span.hours == 0 {
                    continue;
                }
                let (start, end) = (hour, hour + u64::from(span.hours));
                hour = end;
                if start > now_hour {
                    break 'cycles;
                }
                if (start..end).contains(&now_hour) {
                    current = Some((start, span.whereabouts));
                }
                if end <= from_hour {
                    continue;
                }
                let Some(leg) = span.whereabouts.on_the_road else {
                    continue;
                };
                let (begins, ends) = (start * 60, end * 60);
                if busy.as_ref().is_some_and(|(arrival, _)| *arrival > begins) {
                    // Still on an earlier detour: this span is skipped.
                    continue;
                }
                if let Some(trip) = self.trip(leg, begins, ends, minute, person.travel_mode) {
                    if trip.changed {
                        let arrival = trip.plan.arrival().unwrap_or(u64::MAX);
                        busy = Some((arrival, trip));
                    }
                }
            }
        }
        let (arrival, trip) = busy?;
        if minute < arrival {
            return Some(trip.plan.position(minute));
        }
        // Arrived. In a span that began before they did, they wait where
        // they arrived, unless the span puts them there anyway.
        let (start, whereabouts) = current?;
        if start * 60 >= arrival {
            return None;
        }
        if whereabouts.on_the_road.is_none() && whereabouts.place == trip.dest {
            return None;
        }
        Some(NpcPosition::At {
            place: trip.dest,
            site: None,
        })
    }

    /// The travel span along `leg` from minute `start` to `end`, with the
    /// crossing changes logged up to `now`, replanned in `mode`.
    fn trip(&self, leg: RoadLeg, start: u64, end: u64, now: u64, mode: TravelMode) -> Option<Trip> {
        let length = self.road_between(leg.from, leg.to)?.length;
        let dest = leg.to;
        let mut plan = Plan::Schedule {
            leg,
            length,
            start,
            end,
        };
        let mut changed = false;
        // A change at the very minute they set out is already in force.
        let settled = self.changes_by(start);
        if self.blocked_ahead(&plan, start, settled, None, mode) {
            let from = NpcPosition::At {
                place: leg.from,
                site: None,
            };
            plan = self.replan(from, dest, start, settled, mode);
            changed = true;
        }
        let (plan, later) = self.follow_changes(plan, dest, settled, now, mode);
        Some(Trip {
            plan,
            dest,
            changed: changed || later,
        })
    }

    /// How many changes of the crossing log had happened by `minute`, that
    /// minute included.
    fn changes_by(&self, minute: u64) -> usize {
        self.crossing_log
            .partition_point(|change| change.minute <= minute)
    }

    /// `plan` as the crossing changes after the first `settled` ones, up to
    /// `now`, leave it, and whether any of them changed it.
    fn follow_changes(
        &self,
        mut plan: Plan,
        dest: PlaceId,
        settled: usize,
        now: u64,
        mode: TravelMode,
    ) -> (Plan, bool) {
        let mut changed = false;
        for (index, change) in self.crossing_log.iter().enumerate().skip(settled) {
            let at = change.minute;
            if at > now || plan.arrival().is_some_and(|arrival| arrival <= at) {
                break;
            }
            let entries = index + 1;
            match plan {
                Plan::Waiting { at: there } => plan = self.replan(there, dest, at, entries, mode),
                _ if self.blocked_ahead(&plan, at, entries, Some(&change.crossing), mode) => {
                    plan = self.replan(plan.position(at), dest, at, entries, mode);
                    changed = true;
                }
                _ => {}
            }
        }
        (plan, changed)
    }

    /// Where a dismissed follower is on their way home at `minute`, or
    /// waiting there for their schedule. `None` before they were dismissed,
    /// once their schedule has them again, and for someone not dismissed.
    pub(crate) fn homeward_position(&self, person: &Person, minute: u64) -> Option<NpcPosition> {
        let home: &Homeward = person.homeward.as_ref()?;
        if minute < home.since {
            return None;
        }
        if minute == home.since {
            return Some(NpcPosition::At {
                place: home.from,
                site: home.from_site,
            });
        }
        let arrival = if home.from == home.to {
            home.since
        } else {
            let mode = person.travel_mode;
            let start = NpcPosition::At {
                place: home.from,
                site: home.from_site,
            };
            let settled = self.changes_by(home.since);
            let plan = self.replan(start, home.to, home.since, settled, mode);
            let (plan, _) = self.follow_changes(plan, home.to, settled, minute, mode);
            match plan.arrival() {
                Some(arrival) if minute >= arrival => arrival,
                _ => return Some(plan.position(minute)),
            }
        };
        if minute >= self.rejoins_at(person, home.to, arrival) {
            return None;
        }
        Some(NpcPosition::At {
            place: home.to,
            site: home.to_site,
        })
    }

    /// The minute someone who reached `place` at `arrival` takes up their
    /// schedule again: at once when the span they arrive in puts them
    /// there, else when a span begins that is a stay at `place` or travel
    /// setting out from it. ASSUMPTION: within one cycle at most. With no
    /// schedule, at once: home is their post.
    fn rejoins_at(&self, person: &Person, place: PlaceId, arrival: u64) -> u64 {
        let schedule = &person.schedule;
        let cycle = schedule.cycle_hours();
        if cycle == 0 {
            return arrival;
        }
        let arrival_hour = arrival / 60;
        let mut hour = arrival_hour - arrival_hour % cycle;
        let last = arrival_hour + cycle;
        while hour <= last {
            for span in &schedule.spans {
                if span.hours == 0 {
                    continue;
                }
                let (start, end) = (hour, hour + u64::from(span.hours));
                hour = end;
                if end <= arrival_hour {
                    continue;
                }
                let here = &span.whereabouts;
                let stays = here.on_the_road.is_none() && here.place == place;
                if start <= arrival_hour && stays {
                    return arrival;
                }
                let sets_out = here.on_the_road.is_some_and(|leg| leg.from == place);
                if start > arrival_hour && (stays || sets_out) {
                    return start * 60;
                }
            }
        }
        arrival + cycle * 60
    }

    /// True when a crossing on the way still ahead at `minute` is closed to
    /// `mode` once the first `entries` changes had happened. With `only`,
    /// just that crossing is looked at.
    fn blocked_ahead(
        &self,
        plan: &Plan,
        minute: u64,
        entries: usize,
        only: Option<&str>,
        mode: TravelMode,
    ) -> bool {
        plan.ahead(minute).iter().any(|stretch| {
            self.crossings_on(stretch.from, stretch.to)
                .filter(|crossing| only.is_none_or(|key| crossing.key == key))
                .any(|crossing| {
                    !self.open_after(crossing, entries, mode) && self.lies_on(crossing, *stretch)
                })
        })
    }

    fn open_after(&self, crossing: &Crossing, entries: usize, mode: TravelMode) -> bool {
        self.crossing_state_after(&crossing.key, entries)
            .lets(mode, &crossing.modes)
    }

    /// True when `crossing` is on `stretch`, its ends included.
    fn lies_on(&self, crossing: &Crossing, stretch: Stretch) -> bool {
        let Some(road) = self.road_between(stretch.from, stretch.to) else {
            return false;
        };
        let at = crossing.along_from(stretch.from, road.length);
        stretch.start <= at && at <= stretch.end
    }

    /// A new plan from `here` to `dest`, travelled in `mode` from `since`,
    /// with the crossings as they stood after the first `entries` changes.
    fn replan(
        &self,
        here: NpcPosition,
        dest: PlaceId,
        since: u64,
        entries: usize,
        mode: TravelMode,
    ) -> Plan {
        let waiting = Plan::Waiting { at: here };
        // Each way out: the stretch to an end of the road, that end and how
        // far it is.
        let mut ways: Vec<(Option<Stretch>, PlaceId, Distance)> = Vec::new();
        match here {
            NpcPosition::At { place, .. } => ways.push((None, place, Distance::ZERO)),
            NpcPosition::OnRoad { from, to, along } => {
                let Some(road) = self.road_between(from, to) else {
                    return waiting;
                };
                let onward = Stretch {
                    from,
                    to,
                    start: along,
                    end: road.length,
                };
                let back = Stretch {
                    from: to,
                    to: from,
                    start: road.length - along,
                    end: road.length,
                };
                for (stretch, end, strict_start) in [(onward, to, false), (back, from, true)] {
                    let shut = self.crossings_on(from, to).any(|c| {
                        if self.open_after(c, entries, mode) {
                            return false;
                        }
                        let at = c.along_from(stretch.from, road.length);

                        if strict_start {
                            stretch.start < at && at <= stretch.end
                        } else {
                            stretch.start <= at && at <= stretch.end
                        }
                    });
                    if !shut {
                        ways.push((Some(stretch), end, stretch.length()));
                    }
                }
            }
        }
        let best = ways
            .into_iter()
            .filter_map(|(first, end, to_end)| {
                let (rest, path) = self.shortest_open_way(end, dest, entries, mode)?;
                Some((to_end + rest, first, path))
            })
            .min_by_key(|(total, ..)| *total);
        let Some((_, first, path)) = best else {
            return waiting;
        };
        let mut stretches: Vec<Stretch> = first.into_iter().collect();
        for pair in path.windows(2) {
            let length = self
                .road_between(pair[0], pair[1])
                .expect("the way follows roads")
                .length;
            stretches.push(Stretch {
                from: pair[0],
                to: pair[1],
                start: Distance::ZERO,
                end: length,
            });
        }
        Plan::Walk {
            since,
            stretches,
            dest,
            mode,
        }
    }

    /// The length of the shortest way by road from `from` to each place, by
    /// place id, whatever its crossings are doing. `None` where no road
    /// leads.
    pub(crate) fn road_lengths_from(&self, from: PlaceId) -> Vec<Option<Distance>> {
        let mut best: Vec<Option<u32>> = vec![None; self.places.len()];
        let mut open = BinaryHeap::from([Reverse((0u32, from))]);
        while let Some(Reverse((length, here))) = open.pop() {
            if best[here.index()].is_some() {
                continue;
            }
            best[here.index()] = Some(length);
            for road in &self.roads {
                let next = match here {
                    _ if road.a == here => road.b,
                    _ if road.b == here => road.a,
                    _ => continue,
                };
                let through = length.saturating_add(road.length.walk_minutes());
                open.push(Reverse((through, next)));
            }
        }
        let far = |length: Option<u32>| length.map(Distance::from_walk_minutes);
        best.into_iter().map(far).collect()
    }

    /// The shortest way by road from `from` to `to` over roads whose
    /// crossings were all open to `mode` after the first `entries` changes,
    /// as its length and the places along it. Ties go to the lowest place
    /// id.
    fn shortest_open_way(
        &self,
        from: PlaceId,
        to: PlaceId,
        entries: usize,
        mode: TravelMode,
    ) -> Option<(Distance, Vec<PlaceId>)> {
        let count = self.places.len();
        // Precompute open road adjacency once instead of rescanning all roads,
        // crossings and crossing_log entries on every Dijkstra step.
        let mut adj: Vec<Vec<(PlaceId, u64)>> = vec![Vec::new(); count];
        for road in &self.roads {
            if self
                .crossings_on(road.a, road.b)
                .any(|crossing| !self.open_after(crossing, entries, mode))
            {
                continue;
            }
            let len = u64::from(road.length.walk_minutes());
            adj[road.a.index()].push((road.b, len));
            adj[road.b.index()].push((road.a, len));
        }

        let mut best = vec![u64::MAX; count];
        let mut parent: Vec<Option<PlaceId>> = vec![None; count];
        let mut settled = vec![false; count];
        let mut open = BinaryHeap::new();
        *best.get_mut(from.index())? = 0;
        open.push(Reverse((0u64, from)));
        while let Some(Reverse((length, here))) = open.pop() {
            if settled[here.index()] {
                continue;
            }
            settled[here.index()] = true;
            if here == to {
                break;
            }
            for &(next, road_len) in &adj[here.index()] {
                let through = length + road_len;
                if through < best[next.index()] {
                    best[next.index()] = through;
                    parent[next.index()] = Some(here);
                    open.push(Reverse((through, next)));
                }
            }
        }
        if !settled.get(to.index()).copied().unwrap_or(false) {
            return None;
        }
        let mut path = vec![to];
        let mut at = to;
        while let Some(before) = parent[at.index()] {
            path.push(before);
            at = before;
        }
        path.reverse();
        let length = Distance::from_walk_minutes(best[to.index()] as u32);
        Some((length, path))
    }
}
