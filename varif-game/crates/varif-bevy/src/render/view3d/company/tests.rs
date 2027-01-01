use super::*;

fn east(cells: f64) -> DVec2 {
    DVec2::new(cells, 0.0)
}

/// Everyone is as far back along the way as they were, however fast the
/// party goes, and stops when it stops.
#[test]
fn a_trail_is_followed_at_any_pace() {
    for step in [0.03, 0.4, 7.0] {
        let mut trail = Trail::through([east(-10.0), east(0.0)]);
        let mut gone = 0.0;
        while gone < 30.0 {
            gone += step;
            trail.go(east(gone));
            trail.keep(12.0);
            for back in [0.0, 0.35, 2.6, 10.0] {
                let at = trail.at(back);
                assert!((at.x - (gone - back)).abs() < 1e-9, "{step}: {at}");
            }
            assert!(trail.length() >= 10.0);
        }
        let there = trail.at(2.6);
        trail.go(east(gone));
        assert_eq!(trail.at(2.6), there);
        assert!(trail.points.len() < 80, "{}", trail.points.len());
    }
}

#[test]
fn a_trail_goes_round_the_corner_the_party_went_round() {
    let mut trail = Trail::through([east(-5.0), east(0.0)]);
    for i in 1..=8 {
        trail.go(DVec2::new(0.0, f64::from(i) * 0.25));
    }
    assert!(trail.at(1.0).distance(DVec2::new(0.0, 1.0)) < 1e-9);
    assert!(trail.at(3.0).distance(east(-1.0)) < 1e-9);
    assert!(trail.way(4.0).distance(DVec2::X) < 1e-9);
    assert_eq!(trail.at(100.0), east(-5.0), "no farther than its end");
}

#[test]
fn a_new_trail_lies_behind_the_party_or_where_there_is_room() {
    let open = |_: DVec2, _: DVec2| true;
    let end = lie_behind(DVec2::ZERO, DVec2::X, 6.0, open);
    assert!(end.distance(east(-6.0)) < 1e-9, "{end}");
    // A wall close behind: it lies along it or to the front.
    let walled = |_: DVec2, to: DVec2| to.x > -1.5;
    let end = lie_behind(DVec2::ZERO, DVec2::X, 6.0, walled);
    assert!((end.length() - 6.0).abs() < 1e-9 && end.x > -1.5, "{end}");
    let shut = |_: DVec2, _: DVec2| false;
    assert_eq!(lie_behind(DVec2::ZERO, DVec2::X, 6.0, shut), DVec2::ZERO);
}

#[test]
fn the_five_keep_clear_of_the_player_and_of_each_other() {
    for mounted in [false, true] {
        let places: Vec<DVec2> = (0..5)
            .map(|i| slot(i, mounted))
            .map(|(back, aside)| DVec2::new(aside, back))
            .collect();
        for (i, a) in places.iter().enumerate() {
            assert!(a.length() * f64::from(CELL_METRES) > 1.5, "{a}");
            for b in &places[..i] {
                assert!(a.distance(*b) * f64::from(CELL_METRES) > 1.5, "{a} {b}");
            }
        }
    }
}

/// They run out, are gone or busy for a while, and come back to where
/// the party has gone meanwhile.
#[test]
fn an_errand_is_seen_to_go_and_to_come_back() {
    let cells = |xs: [i32; 3]| xs.map(|x| WorldCell::new(x, 0)).to_vec();
    let mut errand = Errand {
        people: vec![PersonId(1)],
        task: varif_core::Task::Forage,
        left_at: 100,
        set_out: 0,
        done: 30,
        in_sight: None,
        plan: Some(varif_core::ErrandPlan {
            way: cells([0, 4, 10]),
            ..Default::default()
        }),
    };
    let party = DVec2::new(0.0, 6.0);
    let at = |errand: &Errand, clock: f64| on_errand(errand, clock, party);
    assert_eq!(at(&errand, 100.0), Some(DVec2::ZERO));
    let out = at(&errand, 102.0).unwrap();
    assert!(out.distance(east(5.0)) < 1e-3, "{out}");
    // Busy about the end of the way, for as long as it takes.
    for clock in 104..400 {
        let busy = at(&errand, clock.into()).unwrap();
        assert!(busy.distance(east(8.5)) < 1.51, "{busy}");
    }
    errand.in_sight = Some(900);
    assert!(at(&errand, 900.0).unwrap().distance(east(10.0)) < 1e-3);
    assert!(at(&errand, 904.0).unwrap().distance(party) < 1e-3);
    // However far the party is by then, they run in close by.
    let far = DVec2::new(0.0, 4000.0);
    let seen = on_errand(&errand, 900.0, far).unwrap();
    assert!(seen.distance(far) < 20.0, "{seen}");
    errand.in_sight = None;
    errand.plan.as_mut().unwrap().beyond = 30;
    assert_eq!(at(&errand, 200.0), None);
    errand.plan = None;
    assert_eq!(at(&errand, 100.0), None);
    // The clock runs on between its seconds, but not past them.
    let mut runners = Runners::default();
    runners.pass(50, 0.1);
    assert_eq!(runners.clock, 49.0);
    runners.pass(50, 0.25);
    assert_eq!(runners.clock, 49.25);
    runners.pass(50, 3.0);
    assert_eq!(runners.clock, 50.0);
}

/// Those who aren't of the five have the first claim to a seat.
#[test]
fn seats_go_to_the_rest_first_and_then_to_the_five() {
    let ids = |ids: std::ops::Range<u32>| ids.map(PersonId).collect::<Vec<_>>();
    let (five, rest) = (ids(1..6), ids(6..9));
    assert_eq!(
        seated(&five, &rest, 0),
        (five.clone(), rest.clone(), vec![])
    );
    let (walk, behind, sit) = seated(&five, &rest, 1);
    assert_eq!((walk, behind), (ids(1..3), vec![]));
    assert_eq!(sit, [ids(6..9), ids(3..6)].concat());
    let many = ids(6..20);
    let (walk, behind, sit) = seated(&five, &many, 1);
    assert_eq!((walk, behind, sit), (five, ids(18..20), ids(6..18)));
}

#[test]
fn the_seats_of_a_wagon_are_in_it() {
    for seat in 0..PEOPLE_PER_WAGON as usize {
        let at = seat_in_wagon(seat, DVec2::NEG_Y, DVec2::X) * f64::from(CELL_METRES);
        assert!(at.x.abs() < 0.75 && at.y.abs() < 1.65, "{seat}: {at}");
    }
}
