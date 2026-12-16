//! The schedule timeline's logic: where a person's schedule puts them at
//! an hour, where everyone is at that hour, and the post a schedule asks
//! for. It reads people files as the editor holds them (places and sites by
//! key), with the rule of [`varif_core::Schedule::at`], so scrubbing needs
//! no simulation. No egui here, so it can be tested.

use varif_core::{PersonFile, SpanData, HOURS_PER_DAY};

/// Where a person is at an hour.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Where {
    /// At a place, at one of its sites or none.
    At { place: String, site: Option<String> },
    /// On the road from one place to another.
    Road { from: String, to: String },
    /// With the party, wherever it goes.
    Party,
}

/// The span the schedule is in at an hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpanAt {
    /// Which span, by its place in the list.
    pub index: usize,
    /// Whole hours already spent in it.
    pub hours_in: u32,
}

/// The length of one round of `spans`, in hours.
pub fn cycle_hours(spans: &[SpanData]) -> u64 {
    spans.iter().map(|span| u64::from(span.hours)).sum()
}

/// The span `spans` are in at `absolute_hour` (counted from hour 0 of year
/// 0), as [`varif_core::Schedule::at`] finds it. `None` for an empty round.
pub fn span_at(spans: &[SpanData], absolute_hour: u64) -> Option<SpanAt> {
    let cycle = cycle_hours(spans);
    if cycle == 0 {
        return None;
    }
    let mut cursor = absolute_hour % cycle;
    for (index, span) in spans.iter().enumerate() {
        let hours = u64::from(span.hours);
        if cursor < hours {
            return Some(SpanAt {
                index,
                hours_in: cursor as u32,
            });
        }
        cursor -= hours;
    }
    None
}

/// Where a span puts a person.
pub fn span_where(span: &SpanData) -> Where {
    match (&span.road_from, &span.road_to) {
        (Some(from), Some(to)) => Where::Road {
            from: from.clone(),
            to: to.clone(),
        },
        _ => Where::At {
            place: span.place.clone(),
            site: span.site.clone(),
        },
    }
}

/// Where `person` is at `absolute_hour`: with the party if they are in it,
/// else where their schedule puts them, else at their post.
pub fn where_at(person: &PersonFile, absolute_hour: u64) -> Where {
    if person.in_party {
        return Where::Party;
    }
    match span_at(&person.schedule.spans, absolute_hour) {
        Some(at) => span_where(&person.schedule.spans[at.index]),
        None => Where::At {
            place: person.at.clone(),
            site: person.site.clone(),
        },
    }
}

/// Everyone in `people` at `absolute_hour`, gathered by where they are, in
/// order of where (place, then site, then the roads, then the party), each
/// group's people in list order.
pub fn everyone_at<'a>(
    people: impl IntoIterator<Item = &'a PersonFile>,
    absolute_hour: u64,
) -> Vec<(Where, Vec<String>)> {
    let mut groups: Vec<(Where, Vec<String>)> = Vec::new();
    for person in people {
        let at = where_at(person, absolute_hour);
        match groups.iter_mut().find(|(group, _)| *group == at) {
            Some((_, keys)) => keys.push(person.key.clone()),
            None => groups.push((at, vec![person.key.clone()])),
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    groups
}

/// The post (place and site) `person`'s schedule puts them at
/// `absolute_hour`, for "set post from schedule", or why there is none.
pub fn post_from_schedule(
    person: &PersonFile,
    absolute_hour: u64,
) -> Result<(String, Option<String>), String> {
    let Some(at) = span_at(&person.schedule.spans, absolute_hour) else {
        return Err("There is no timed round to take a post from.".to_string());
    };
    match span_where(&person.schedule.spans[at.index]) {
        Where::At { place, site } => Ok((place, site)),
        _ => Err("The schedule has them on the road at the start.".to_string()),
    }
}

/// The hour of the day of an absolute hour, from 0 to 23.
pub fn hour_of_day(absolute_hour: u64) -> u64 {
    absolute_hour % u64::from(HOURS_PER_DAY)
}

/// The first hour of the day `absolute_hour` falls in.
pub fn start_of_day(absolute_hour: u64) -> u64 {
    absolute_hour - hour_of_day(absolute_hour)
}

/// How far the scrubber reaches for a round of `spans`: a day, or the
/// whole round when it is longer.
pub fn scrub_hours(spans: &[SpanData]) -> u64 {
    cycle_hours(spans).max(u64::from(HOURS_PER_DAY))
}

/// The roads a travel span may take, as (from, to) in both directions, from
/// the world's roads as (one end, the other).
pub fn road_legs(roads: &[(String, String)]) -> Vec<(String, String)> {
    roads
        .iter()
        .flat_map(|(a, b)| [(a.clone(), b.clone()), (b.clone(), a.clone())])
        .collect()
}

/// Puts `span` on the road from `from` to `to`, or off the road with
/// `None`. A travel span's place is where the road ends.
pub fn set_road_leg(span: &mut SpanData, leg: Option<(String, String)>) {
    match leg {
        Some((from, to)) => {
            if span.place != to {
                span.site = None;
            }
            span.place = to.clone();
            span.road_from = Some(from);
            span.road_to = Some(to);
        }
        None => {
            span.road_from = None;
            span.road_to = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::logic::{people_from, TEST_MAIN};
    use varif_core::{load_world_with, SiteId};

    fn person(key: &str) -> PersonFile {
        people_from(TEST_MAIN, None, &[])
            .unwrap()
            .into_iter()
            .find(|person| person.key == key)
            .unwrap()
    }

    fn at(place: &str, site: &str) -> Where {
        Where::At {
            place: place.to_string(),
            site: Some(site.to_string()),
        }
    }

    /// The start of the day a new game begins on.
    fn first_day() -> u64 {
        let world = load_world_with(TEST_MAIN, None, &[]).unwrap();
        start_of_day(world.absolute_hour())
    }

    #[test]
    fn the_editor_reads_a_schedule_as_the_game_does() {
        let world = load_world_with(TEST_MAIN, None, &[]).unwrap();
        for key in ["bren", "iorvyn"] {
            let file = person(key);
            let schedule = &world.people.iter().find(|p| p.key == key).unwrap().schedule;
            let place = |id: varif_core::PlaceId| world.place(id).unwrap();
            let site = |p: varif_core::PlaceId, s: Option<SiteId>| {
                s.map(|s| place(p).site(s).unwrap().key.clone())
            };
            for hour in (0..2 * cycle_hours(&file.schedule.spans)).step_by(7) {
                let game = schedule.at(hour).unwrap();
                let editor = where_at(&file, hour);
                let expected = match game.on_the_road {
                    Some(leg) => Where::Road {
                        from: place(leg.from).key.clone(),
                        to: place(leg.to).key.clone(),
                    },
                    None => Where::At {
                        place: place(game.place).key.clone(),
                        site: site(game.place, game.site),
                    },
                };
                assert_eq!(editor, expected, "{key} at hour {hour}");
            }
        }
    }

    /// Done when (roadmap step 23): scrubbing a day shows NPCs moving
    /// between sites. Bren works the farms, then the inn, then the market.
    #[test]
    fn scrubbing_the_first_day_moves_bren_between_sites() {
        let people = people_from(TEST_MAIN, None, &[]).unwrap();
        let day = first_day();
        let bren_at = |hour: u64| {
            everyone_at(&people, day + hour)
                .into_iter()
                .find(|(_, keys)| keys.contains(&"bren".to_string()))
                .map(|(at, _)| at)
                .unwrap()
        };
        assert_eq!(bren_at(2), at("yhlgrym", "farms"));
        assert_eq!(bren_at(12), at("yhlgrym", "inn"));
        assert_eq!(bren_at(20), at("yhlgrym", "market"));
        assert_eq!(bren_at(26), at("yhlgrym", "farms"));
    }

    #[test]
    fn everyone_is_somewhere_once_and_the_groups_are_in_order() {
        let people = people_from(TEST_MAIN, None, &[]).unwrap();
        let groups = everyone_at(&people, first_day() + 5);
        let counted: usize = groups.iter().map(|(_, keys)| keys.len()).sum();
        assert_eq!(counted, people.len());
        assert!(groups.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    /// The post comes from the span at the hour. With no spans, or on the
    /// road, there is none to take; with no spans the person stands at
    /// their post, or with the party.
    #[test]
    fn the_post_comes_from_the_span_at_the_hour() {
        let bren = person("bren");
        let day = first_day();
        assert_eq!(
            post_from_schedule(&bren, day + 12),
            Ok(("yhlgrym".to_string(), Some("inn".to_string())))
        );
        let mut idle = bren.clone();
        idle.schedule.spans.clear();
        assert!(post_from_schedule(&idle, day).is_err());
        assert_eq!(where_at(&idle, day), at("yhlgrym", "farms"));
        idle.in_party = true;
        assert_eq!(where_at(&idle, day), Where::Party);

        // A courier on the road between posts has no post to take.
        let iorvyn = person("iorvyn");
        let road = (0..cycle_hours(&iorvyn.schedule.spans))
            .find(|&hour| matches!(where_at(&iorvyn, hour), Where::Road { .. }))
            .expect("iorvyn is on the road at some hour");
        assert!(post_from_schedule(&iorvyn, road).is_err(), "hour {road}");
    }

    #[test]
    fn a_travel_span_takes_an_existing_road_and_ends_where_it_does() {
        let roads = vec![("falls".to_string(), "yhlgrym".to_string())];
        let legs = road_legs(&roads);
        assert_eq!(
            legs,
            vec![
                ("falls".to_string(), "yhlgrym".to_string()),
                ("yhlgrym".to_string(), "falls".to_string()),
            ]
        );
        let mut span = SpanData {
            hours: 15,
            place: "falls".to_string(),
            site: None,
            road_from: None,
            road_to: None,
        };
        set_road_leg(&mut span, Some(legs[0].clone()));
        assert_eq!(span.place, "yhlgrym");
        assert_eq!(
            span_where(&span),
            Where::Road {
                from: "falls".to_string(),
                to: "yhlgrym".to_string()
            }
        );
        set_road_leg(&mut span, None);
        assert_eq!(
            span_where(&span),
            Where::At {
                place: "yhlgrym".to_string(),
                site: None
            }
        );
    }

    #[test]
    fn the_scrubber_covers_a_day_or_the_whole_round() {
        assert_eq!(scrub_hours(&[]), 24);
        assert_eq!(scrub_hours(&person("bren").schedule.spans), 24);
        assert!(scrub_hours(&person("iorvyn").schedule.spans) > 24);
        assert_eq!(start_of_day(24 * 9 + 5), 24 * 9);
        assert_eq!(hour_of_day(24 * 9 + 5), 5);
    }
}
