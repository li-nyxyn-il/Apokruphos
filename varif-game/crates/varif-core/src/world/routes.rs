//! Roads and routes: the road records, and finding places, neighbours and routes between them.

use super::*;

/// A road joins two places and can be walked in either direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RoadText")]
pub struct Road {
    pub a: PlaceId,
    pub b: PlaceId,
    /// How long the road is.
    pub length: Distance,
    /// The chance out of 100 of an encounter, once for each calendar day a
    /// travel order spends on this road.
    pub encounter_chance: u32,
}

/// How near a leaguestone a camp must be to lie at its foot. PLACEHOLDER:
/// half a league.
pub const LEAGUESTONE_REACH: Distance = Distance::from_walk_minutes(30);

/// An old standing stone by the road between two places. Wraiths keep away
/// from it (Rites and Wards design).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaguestone {
    pub a: PlaceId,
    pub b: PlaceId,
    /// How far along the road it stands, from `a`.
    pub at: Distance,
}

/// A road as a save writes it. A save from before lengths were
/// [`Distance`]s has whole `leagues` instead of a `length`.
#[derive(Deserialize)]
pub(super) struct RoadText {
    a: PlaceId,
    b: PlaceId,
    #[serde(default)]
    length: Distance,
    #[serde(default)]
    leagues: u32,
    encounter_chance: u32,
}

impl From<RoadText> for Road {
    fn from(text: RoadText) -> Road {
        Road {
            a: text.a,
            b: text.b,
            length: legacy_length(text.length, text.leagues),
            encounter_chance: text.encounter_chance,
        }
    }
}

/// The length a save gives, plus its old whole leagues. A save writes one or
/// the other, and the one it leaves out reads as zero.
pub(super) fn legacy_length(length: Distance, leagues: u32) -> Distance {
    length + Distance::from_leagues(leagues)
}

impl Road {
    pub fn joins(&self, x: PlaceId, y: PlaceId) -> bool {
        (self.a == x && self.b == y) || (self.a == y && self.b == x)
    }

    /// How long walking the road takes.
    pub fn time_on_foot(self) -> GameMinutes {
        time_on_foot(self.length)
    }

    /// How long the road takes in `mode`.
    pub fn time_by(self, mode: TravelMode) -> GameMinutes {
        mode.time_for(Terrain::Road, self.length)
    }

    /// The far end of the road as seen from `from`, if the road touches it.
    pub fn other_end(&self, from: PlaceId) -> Option<PlaceId> {
        if self.a == from {
            Some(self.b)
        } else if self.b == from {
            Some(self.a)
        } else {
            None
        }
    }
}

/// The shortest way by road from one place to another, from [`World::reachable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub to: PlaceId,
    /// The total length of the route.
    pub length: Distance,
    /// How long it takes in the party's travel mode.
    pub time: GameMinutes,
    /// How many roads the route walks.
    pub roads: u32,
    /// The neighbouring place to travel to first.
    pub first_step: PlaceId,
}

/// The choice with its `next` written in full: inside a quest's dialogue a
/// bare node key means that quest's node, `quest/node`.
pub(super) fn qualified(mut choice: Choice, quest: Option<&str>) -> Choice {
    if let (Some(quest), Some(next)) = (quest, &choice.next) {
        if next != BACK && !next.contains('/') {
            choice.next = Some(format!("{quest}/{next}"));
        }
    }
    choice
}

/// A choice on offer, with the id of the topic it came from, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offered {
    pub choice: Choice,
    pub topic: Option<String>,
}

/// One way from a place to another along a chain of roads, from
/// [`World::routes_between`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Itinerary {
    /// Every place the party walks to in turn. The last is the destination;
    /// the place it sets out from is left out.
    pub stops: Vec<PlaceId>,
    pub length: Distance,
    /// How long it takes in the party's travel mode.
    pub time: GameMinutes,
}

impl World {
    /// Finds a place by its key or its name, ignoring case.
    pub fn find_place(&self, text: &str) -> Option<PlaceId> {
        let wanted = text.trim().to_lowercase();
        self.places
            .iter()
            .position(|p| p.key.to_lowercase() == wanted || p.name.to_lowercase() == wanted)
            .map(|i| PlaceId(i as u32))
    }

    pub fn road_between(&self, x: PlaceId, y: PlaceId) -> Option<&Road> {
        self.roads.iter().find(|r| r.joins(x, y))
    }

    /// The places one road away from `from`, each with the road that leads there.
    pub fn neighbours(&self, from: PlaceId) -> Vec<(PlaceId, &Road)> {
        self.roads
            .iter()
            .filter_map(|r| r.other_end(from).map(|to| (to, r)))
            .collect()
    }

    /// Every way from `from` to `to` that never passes the same place twice,
    /// found by a depth-first search. Quickest first, then shortest, then
    /// fewest stops; ties keep the order the search found them in.
    ///
    /// The number of ways grows quickly on a map with many loops, so this is
    /// meant for maps the size of a region, not a continent.
    pub fn routes_between(&self, from: PlaceId, to: PlaceId) -> Vec<Itinerary> {
        if from == to || self.place(from).is_none() || self.place(to).is_none() {
            return Vec::new();
        }
        let mut visited = vec![false; self.places.len()];
        let mut path = Vec::new();
        let mut found = Vec::new();
        self.search(from, to, &mut visited, &mut path, &mut found);

        let mut routes: Vec<Itinerary> = found
            .into_iter()
            .map(|stops| {
                let (mut length, mut time) = (Distance::ZERO, GameMinutes::ZERO);
                let mut at = from;
                for &next in &stops {
                    let road = self.road_between(at, next).expect("the search walks roads");
                    length += road.length;
                    time += road.time_by(self.travel_mode);
                    at = next;
                }
                Itinerary {
                    stops,
                    length,
                    time,
                }
            })
            .collect();
        routes.sort_by_key(|r| (r.time, r.length, r.stops.len()));
        routes
    }

    /// The single quickest route from `from` to `to` (breaking ties by
    /// shortest length, fewest stops, and lowest place index), found by
    /// Dijkstra in polynomial time.
    pub fn shortest_route(&self, from: PlaceId, to: PlaceId) -> Option<Itinerary> {
        if from == to || self.place(from).is_none() || self.place(to).is_none() {
            return None;
        }
        let count = self.places.len();
        let mut best: Vec<Option<(GameMinutes, Distance, usize)>> = vec![None; count];
        let mut parent: Vec<Option<PlaceId>> = vec![None; count];
        let mut settled = vec![false; count];
        best[from.index()] = Some((GameMinutes::ZERO, Distance::ZERO, 0));

        loop {
            let next = (0..count)
                .filter(|&i| !settled[i])
                .filter_map(|i| best[i].map(|cost| (cost, i)))
                .min();
            let Some(((time, length, stops), i)) = next else {
                break;
            };
            settled[i] = true;
            let here = PlaceId(i as u32);
            if here == to {
                let mut path = vec![to];
                let mut at = to;
                while let Some(prev) = parent[at.index()] {
                    if prev == from {
                        break;
                    }
                    path.push(prev);
                    at = prev;
                }
                path.reverse();
                return Some(Itinerary {
                    stops: path,
                    length,
                    time,
                });
            }
            for (nbr, road) in self.neighbours(here) {
                if settled[nbr.index()] {
                    continue;
                }
                let candidate = (
                    time + road.time_by(self.travel_mode),
                    length + road.length,
                    stops + 1,
                );
                let better = best[nbr.index()].is_none_or(|old| candidate < old);
                if better {
                    best[nbr.index()] = Some(candidate);
                    parent[nbr.index()] = Some(here);
                }
            }
        }
        None
    }

    /// One step of the depth-first search behind [`World::routes_between`].
    pub(super) fn search(
        &self,
        at: PlaceId,
        to: PlaceId,
        visited: &mut [bool],
        path: &mut Vec<PlaceId>,
        found: &mut Vec<Vec<PlaceId>>,
    ) {
        if at == to {
            found.push(path.clone());
            return;
        }
        visited[at.index()] = true;
        for (next, _) in self.neighbours(at) {
            if !visited[next.index()] {
                path.push(next);
                self.search(next, to, visited, path, found);
                path.pop();
            }
        }
        visited[at.index()] = false;
    }

    /// Every place the party could walk to from `from` by any chain of roads,
    /// with the shortest route to each. Nearest first; `from` is left out.
    pub fn reachable(&self, from: PlaceId) -> Vec<Route> {
        // Dijkstra's shortest paths. The map is small, so a plain scan for the
        // nearest unsettled place is enough and keeps the order deterministic.
        let count = self.places.len();
        let mut best: Vec<Option<Route>> = vec![None; count];
        let mut settled = vec![false; count];
        if from.index() >= count {
            return Vec::new();
        }
        best[from.index()] = Some(Route {
            to: from,
            length: Distance::ZERO,
            time: GameMinutes::ZERO,
            roads: 0,
            first_step: from,
        });

        loop {
            let next = (0..count)
                .filter(|&i| !settled[i])
                .filter_map(|i| best[i].map(|r| (r.length, r.roads, i)))
                .min();
            let Some((_, _, i)) = next else { break };
            settled[i] = true;
            let here = best[i].expect("a settled place has a route");

            for (to, road) in self.neighbours(PlaceId(i as u32)) {
                let candidate = Route {
                    to,
                    length: here.length + road.length,
                    time: here.time + road.time_by(self.travel_mode),
                    roads: here.roads + 1,
                    first_step: if here.roads == 0 { to } else { here.first_step },
                };
                let better = best[to.index()].is_none_or(|old| {
                    (candidate.length, candidate.roads) < (old.length, old.roads)
                });
                if !settled[to.index()] && better {
                    best[to.index()] = Some(candidate);
                }
            }
        }

        let mut routes: Vec<Route> = best
            .into_iter()
            .flatten()
            .filter(|r| r.to != from)
            .collect();
        routes.sort_by(|x, y| {
            (x.length, x.roads, self.place_name(x.to)).cmp(&(
                y.length,
                y.roads,
                self.place_name(y.to),
            ))
        });
        routes
    }
}

impl World {
    /// How far along `journey`, from its start, each leaguestone by its road
    /// stands.
    pub fn leaguestones_along(&self, journey: Journey) -> impl Iterator<Item = Distance> + '_ {
        self.leaguestones.iter().filter_map(move |stone| {
            if (stone.a, stone.b) == (journey.from, journey.to) {
                Some(stone.at)
            } else if (stone.b, stone.a) == (journey.from, journey.to) {
                Some(journey.length - stone.at)
            } else {
                None
            }
        })
    }

    /// Whether the party stands at a leaguestone, within
    /// [`LEAGUESTONE_REACH`].
    pub fn at_leaguestone(&self) -> bool {
        self.journey.is_some_and(|journey| {
            self.leaguestones_along(journey).any(|at| {
                at <= journey.walked + LEAGUESTONE_REACH && journey.walked <= at + LEAGUESTONE_REACH
            })
        })
    }

    /// Whether wraiths keep out of the camp: it lies at a leaguestone, or
    /// someone watches by a fire. The fire is the night's wood burning, or
    /// wood the party still has to burn.
    pub fn camp_is_warded(&self) -> bool {
        self.camped
            && (self.at_leaguestone()
                || self.watching().is_some() && (self.fire_burns() || self.can_burn_a_fire()))
    }

    /// Whether the camp's fire is still alight.
    fn fire_burns(&self) -> bool {
        self.fire_until
            .is_some_and(|until| self.absolute_minute() <= until)
    }

    /// Whether the party has wood for a camp fire, and somewhere to light one.
    pub fn can_burn_a_fire(&self) -> bool {
        !self.rough_halt && self.party_holding(ItemType::Wood) > 0
    }

    /// The living members of the party, the player first.
    pub fn party_ids(&self) -> Vec<PersonId> {
        self.party_members()
    }

    /// Who keeps the watch, if they are still there to keep it.
    pub fn watching(&self) -> Option<PersonId> {
        self.watcher
            .filter(|id| self.camped && self.party_members().contains(id))
    }
}
