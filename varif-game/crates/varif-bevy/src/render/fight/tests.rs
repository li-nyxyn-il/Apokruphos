use super::*;
use crate::game::testing::messages;
use varif_core::combat::{
    CombatEvent, Combatant, Contact, Fight, FightGrid, Plan, Struck, WhiffReason,
};
use varif_core::PersonId;

const A: ActorKey = ActorKey(1);
const B: ActorKey = ActorKey(2);
const F: ActorKey = ActorKey(9);

/// A 12 by 9 field, party A and B on the left, foe F on the right,
/// with the left column as the way out.
fn field() -> Fight {
    let mut grid = FightGrid::open(12, 9);
    for y in 0..9 {
        grid.exits.insert(Cell::new(0, y));
    }
    Fight::new(
        0,
        1,
        grid,
        [
            Combatant::new(A, Side::PARTY, Cell::new(2, 4)),
            Combatant::new(B, Side::PARTY, Cell::new(2, 6)),
            Combatant::new(F, Side(1), Cell::new(9, 4)),
        ],
    )
}

#[test]
fn the_first_of_the_party_is_chosen_and_a_new_round_starts_afresh() {
    let mut fight = field();
    let mut book = PlanBook::default();
    book.follow(&fight);
    assert_eq!(book.selected, Some(A));
    book.push(&fight, &[Order::Defend]);
    book.follow(&fight);
    assert_eq!(book.orders[&A], vec![Order::Defend]);
    fight.round += 1;
    book.follow(&fight);
    assert!(book.orders.is_empty());
}

#[test]
fn taps_choose_move_and_strike() {
    let fight = field();
    let mut book = PlanBook::default();
    book.follow(&fight);
    book.tap(&fight, Cell::new(2, 6));
    assert_eq!(book.selected, Some(B));
    book.tap(&fight, Cell::new(4, 6));
    assert_eq!(
        book.orders[&B],
        vec![Order::MoveToTile {
            cell: Cell::new(4, 6)
        }]
    );
    // F is out of reach: close in, then strike.
    book.tap(&fight, Cell::new(9, 4));
    assert_eq!(
        book.orders[&B][1..],
        [
            Order::MoveToActor {
                target: F,
                band: RangeBand::Engaged
            },
            Order::Attack {
                target: F,
                heavy: false
            }
        ]
    );

    // A strike in reach needs no closing.
    let mut fight = field();
    fight.fighters.get_mut(&F).unwrap().cell = Cell::new(3, 4);
    let mut book = PlanBook::default();
    book.follow(&fight);
    book.tap(&fight, Cell::new(3, 4));
    assert_eq!(
        book.orders[&A],
        vec![Order::Attack {
            target: F,
            heavy: false
        }]
    );
}

#[test]
fn the_call_name_button_wards_the_next_companion_tapped() {
    let mut fight = field();
    let mut book = PlanBook::default();
    book.follow(&fight);
    let call = Order::CallName { target: B };
    // The companion is two cells off: go to them first.
    book.calling = true;
    book.tap(&fight, fight.fighter(B).unwrap().cell);
    let close = Order::MoveToActor {
        target: B,
        band: RangeBand::Engaged,
    };
    assert_eq!(book.orders[&A], [close, call]);
    assert_eq!(book.selected, Some(A), "still the caller's plan");
    assert!(!book.calling, "the call is for one tap");
    book.clear();
    // Beside them there is no need, and a foe does not answer.
    fight.fighters.get_mut(&B).unwrap().cell = Cell::new(2, 5);
    book.calling = true;
    book.tap(&fight, Cell::new(9, 4));
    assert!(book.calling && book.note.is_some());
    book.tap(&fight, Cell::new(2, 5));
    assert_eq!(book.orders[&A], [call]);
}

#[test]
fn the_rite_button_speaks_a_rite_at_the_next_spirit_tapped() {
    let mut fight = field();
    let mut book = PlanBook::default();
    book.follow(&fight);
    // A plain foe answers no rite: nothing is queued.
    book.rite = true;
    book.tap(&fight, Cell::new(9, 4));
    assert!(book.orders.get(&A).is_none_or(|o| o.is_empty()));
    assert!(book.note.is_some());
    assert!(book.rite, "still waiting for a spirit");
    book.rite = false;
    // A kryptid can be struck, but after Rite it is spoken a rite at.
    fight.fighters.get_mut(&F).unwrap().spirit = Some(varif_core::mob::Spirit::Daemon);
    book.tap(&fight, Cell::new(9, 4));
    assert!(matches!(book.orders[&A].last(), Some(Order::Attack { .. })));
    book.clear();
    // Without the litany there is no rite: the screen says so and adds
    // nothing.
    book.rite = true;
    book.tap(&fight, Cell::new(9, 4));
    assert!(book.orders.get(&A).is_none_or(|o| o.is_empty()));
    assert!(book.note.as_deref().unwrap().contains("litany"));
    fight.fighters.get_mut(&A).unwrap().rites.litany = true;
    book.rite = true;
    book.tap(&fight, Cell::new(9, 4));
    assert_eq!(book.orders[&A].last(), Some(&Order::Rite { target: F }));
    assert!(!book.rite, "the rite is for one tap");
    // Willpower 100 on top of the litany's 40, what would add more, and
    // that a daemon would not answer this speaker.
    let odds = "50% to speak the rite. Missing: the spirit's name, Yhlgori.";
    assert_eq!(
        book.note,
        Some(format!("{odds} A daemon answers only to a Kraiark."))
    );
    // A wraith does: first the naming, then the reversal.
    use varif_core::combat::Binding;
    for (bound, says) in [
        (None, "The naming: it holds the spirit for the reversal."),
        (
            Some(Binding { by: A, rounds: 1 }),
            "The reversal: it sends the spirit back.",
        ),
        (
            Some(Binding { by: B, rounds: 1 }),
            "Another speaker holds it, and only they can finish.",
        ),
    ] {
        let foe = fight.fighters.get_mut(&F).unwrap();
        foe.spirit = Some(varif_core::mob::Spirit::Wraith);
        foe.bound = bound;
        book.clear();
        book.tap(&fight, Cell::new(9, 4));
        assert_eq!(book.note, Some(format!("{odds} {says}")));
    }
}

/// A plan that runs out of round says so, and a plan never outgrows
/// the round: past six orders a push is refused with a note.
#[test]
fn a_plan_never_outgrows_the_round() {
    let fight = field();
    let mut book = PlanBook::default();
    book.follow(&fight);
    // Three sub-steps of walking, then a close and a strike that never
    // start.
    book.tap(&fight, Cell::new(5, 4));
    assert_eq!(book.note, None);
    book.tap(&fight, Cell::new(9, 4));
    assert!(book.note.as_deref().unwrap().contains("runs out"));

    let mut book = PlanBook::default();
    book.follow(&fight);
    for _ in 0..8 {
        book.push(&fight, &[Order::Defend]);
    }
    assert_eq!(book.orders[&A].len(), 6);
    assert!(book.note.is_some());
    book.undo();
    assert_eq!(book.orders[&A].len(), 5);
    book.clear();
    assert!(!book.orders.contains_key(&A));
}

#[test]
fn the_timeline_says_what_runs_on_each_sub_step() {
    let fight = field();
    let mut book = PlanBook::default();
    book.follow(&fight);
    book.push(
        &fight,
        &[
            Order::Defend,
            Order::MoveToTile {
                cell: Cell::new(4, 4),
            },
        ],
    );
    let line = book.timeline(&fight, A);
    assert_eq!(order_label(line[0]), "Defend");
    assert_eq!(order_label(line[1]), "Move");
    assert_eq!(order_label(line[5]), "");
    assert_eq!(book.path(&fight, A), vec![Cell::new(3, 4), Cell::new(4, 4)]);
    let plans = book.plans(&fight);
    assert_eq!(plans.len(), 2);
    assert!(plans[&B].orders.is_empty());
}

#[test]
fn a_tap_finds_its_cell() {
    let centre = Vec2::new(600.0, 300.0);
    let size = Vec2::new(1200.0, 900.0);
    assert_eq!(
        cell_at(centre, size, 12, 9, Vec2::new(1.0, -149.0)),
        Some(Cell::new(0, 0))
    );
    assert_eq!(
        cell_at(centre, size, 12, 9, Vec2::new(1199.0, 749.0)),
        Some(Cell::new(11, 8))
    );
    assert_eq!(cell_at(centre, size, 12, 9, Vec2::new(-1.0, 0.0)), None);
}

#[test]
fn the_field_fits_a_phone_and_a_desktop() {
    let phone = field_size(Vec2::new(390.0, 844.0), 12, 9);
    assert!(phone.x <= 390.0 && phone.y <= 844.0 * 0.55 + 0.1);
    assert!((phone.x / 12.0 - phone.y / 9.0).abs() < 0.01);
    let desk = field_size(Vec2::new(1920.0, 1080.0), 12, 9);
    assert!(desk.y <= 1080.0 * 0.55 + 0.1);
}

#[test]
fn a_fighter_slides_along_the_cells_it_entered() {
    let from = Cell::new(0, 0);
    let cells = [Cell::new(1, 0), Cell::new(2, 0)];
    assert_eq!(position(from, &cells, 0.0), Vec2::new(0.0, 0.0));
    assert_eq!(position(from, &cells, 0.5), Vec2::new(1.0, 0.0));
    assert_eq!(position(from, &cells, 1.0), Vec2::new(2.0, 0.0));
    assert_eq!(position(from, &[], 0.7), Vec2::new(0.0, 0.0));
}

fn board_of(fight: &Fight) -> Board {
    Board {
        fight: fight.id,
        width: fight.grid.width,
        height: fight.grid.height,
        blocked: fight.grid.blocked.clone(),
        exits: fight.grid.exits.clone(),
        tokens: fight
            .fighters
            .values()
            .map(|f| {
                let token = Token {
                    key: f.key,
                    side: f.side,
                    cell: f.cell,
                    health: f.health,
                    max_health: f.max_health,
                    standing: f.standing,
                    bound: f.bound.is_some(),
                    haunting: String::new(),
                    player: false,
                    name: format!("{}", f.key.0),
                };
                (f.key, token)
            })
            .collect(),
        origin: fight.grid.origin,
    }
}

#[test]
fn a_played_round_becomes_one_beat_a_sub_step_ending_where_the_world_is() {
    let mut fight = field();
    let start = board_of(&fight);
    let plans: BTreeMap<ActorKey, Plan> = [
        (
            A,
            Plan::of([Order::MoveToActor {
                target: F,
                band: RangeBand::Engaged,
            }]),
        ),
        (B, Plan::of([Order::Flee])),
        (
            F,
            Plan::of([Order::MoveToTile {
                cell: Cell::new(7, 4),
            }]),
        ),
    ]
    .into_iter()
    .collect();
    let events = fight.resolve_round(&plans).unwrap();
    let beats = beats(&start, 1, &events);
    assert_eq!(beats.len(), STEPS);
    let end = &beats.last().unwrap().after;
    for f in fight.fighters.values() {
        assert_eq!(end.tokens[&f.key].cell, f.cell, "{:?}", f.key);
        assert_eq!(end.tokens[&f.key].standing, f.standing, "{:?}", f.key);
        assert_eq!(end.tokens[&f.key].health, f.health, "{:?}", f.key);
    }
    assert!(beats
        .iter()
        .flat_map(|b| &b.lines)
        .any(|l| l.contains("runs from the fight")));
}

/// The health falls and the mark shows as the beat ends; the mark stays up
/// for [`MARK_SECONDS`] and the pack is told apart by number.
#[test]
fn a_strike_marks_its_target_as_their_health_falls() {
    let mut start = board_of(&field());
    for (key, name) in [(A, "Wolf"), (B, "Fox"), (F, "Wolf")] {
        start.tokens.get_mut(&key).unwrap().name = name.into();
    }
    number_namesakes(&mut start.tokens);
    let names: Vec<_> = start.tokens.values().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Wolf 1", "Fox", "Wolf 2"]);

    let strike = |target, hit, damage, contact| CombatEvent::AttackResolved {
        attacker: A,
        target,
        hit,
        damage,
        struck: Struck::Health,
        contact,
    };
    let events = [
        CombatEvent::SubStepBegan { n: 1 },
        strike(F, true, 9, Contact::Clean),
        strike(F, true, 4, Contact::Glancing),
        strike(F, false, 0, Contact::Clean),
        CombatEvent::StrikeWhiffed {
            attacker: F,
            target: B,
            reason: WhiffReason::OutOfReach,
        },
        CombatEvent::Downed { actor: B },
    ];
    let full = start.tokens[&F].health;
    let mut screen = FightScreen {
        queue: beats(&start, 1, &events).into(),
        board: Some(start),
        ..FightScreen::default()
    };
    assert!(screen.marks.is_empty());
    screen.finish_beat();
    let said: Vec<_> = screen
        .marks
        .iter()
        .map(|m| (m.target, m.blow.words()))
        .collect();
    let said: Vec<_> = said.iter().map(|(key, s)| (*key, s.as_str())).collect();
    assert_eq!(
        said,
        [
            (F, "-9"),
            (F, "Glancing -4"),
            (F, "Miss"),
            (B, "Out of reach")
        ]
    );
    let tokens = &screen.board.as_ref().unwrap().tokens;
    let max = tokens[&F].max_health;
    assert_eq!(health_words(&tokens[&F]), format!("{}/{max}", full - 13));
    assert_eq!(health_words(&tokens[&B]), "Down");
    screen.age_marks(MARK_SECONDS / 2.0);
    assert_eq!(screen.marks.len(), 4);
    screen.age_marks(MARK_SECONDS);
    assert!(screen.marks.is_empty());
}

#[test]
fn skipping_plays_the_rest_at_once() {
    let fight = field();
    let start = board_of(&fight);
    let mut moved = start.clone();
    moved.tokens.get_mut(&A).unwrap().cell = Cell::new(3, 4);
    let mut screen = FightScreen {
        board: Some(start),
        ..FightScreen::default()
    };
    for _ in 0..3 {
        screen.queue.push_back(Beat {
            round: 1,
            n: 1,
            moves: BTreeMap::new(),
            lines: vec!["a line".into()],
            blows: vec![(F, Blow::Miss)],
            after: moved.clone(),
        });
    }
    assert!(screen.playing());
    screen.skip();
    assert!(!screen.playing());
    assert_eq!(screen.board, Some(moved));
    assert_eq!(screen.log.len(), 3);
    assert!(screen.marks.is_empty(), "a whole round at once is no use");
}

// ---- in the app ------------------------------------------------------------

/// Yhlgrym with the fight screen, the party beside Bren, and Bren to
/// pick a fight with.
fn fight_app() -> (App, PersonId) {
    use crate::render::view2d::people::tests::{into_yhlgrym, person, put_party, short_of_bren};
    use crate::render::view2d::town::view::{core, town_app_with};
    let mut app = town_app_with(|app| {
        app.add_plugins(FightScreenPlugin);
    });
    into_yhlgrym(&mut app);
    let beside = short_of_bren(&app, 1);
    put_party(&mut app, beside);
    let bren = person(core(&app), "bren");
    (app, bren)
}

#[test]
fn a_fight_waits_for_the_party_s_plans_and_plays_each_round_back() {
    let (mut app, foe) = fight_app();
    app.world_mut()
        .write_message(GameCommand(Command::BeginFight { person: foe }));
    app.update();
    app.update();
    let world = &app.world().resource::<GameWorld>().0;
    let round = world.fight.as_ref().expect("the fight waits").fight.round;
    assert_eq!(round, 1);
    let screen = app.world().resource::<FightScreen>();
    assert!(screen.board.is_some());
    assert!(!screen.playing());
    assert!(app.world().resource::<PlanBook>().selected.is_some());

    // Everyone's health stands in a row of their own, theirs and ours.
    let mut wanted: Vec<_> = screen.board.as_ref().unwrap().tokens.values().collect();
    wanted.sort_by_key(|t| t.key);
    let wanted: Vec<_> = wanted.iter().map(|t| (t.key, health_words(t))).collect();
    assert!(wanted.len() > 1);
    let world = app.world_mut();
    let mut rows = world.query::<(&HealthWords, &Text)>();
    let mut shown: Vec<_> = rows.iter(world).map(|(w, t)| (w.0, t.0.clone())).collect();
    shown.sort();
    assert_eq!(shown, wanted);

    // Go with no orders: everyone of the party holds.
    let plans = {
        let world = &app.world().resource::<GameWorld>().0;
        let book = app.world().resource::<PlanBook>();
        book.plans(&world.fight.as_ref().unwrap().fight)
    };
    app.world_mut()
        .write_message(GameCommand(Command::SubmitPlans { plans }));
    app.update();
    assert!(messages::<CommandRefused>(&app).is_empty());
    let screen = app.world().resource::<FightScreen>();
    assert_eq!(screen.queue.len(), STEPS);
    let world = &app.world().resource::<GameWorld>().0;
    if let Some(active) = &world.fight {
        assert_eq!(active.fight.round, 2);
        assert_eq!(
            app.world().resource::<PlanBook>().at,
            Some((active.fight.id, 2))
        );
    }
    app.world_mut().resource_mut::<FightScreen>().skip();
    app.update();
    let screen = app.world().resource::<FightScreen>();
    assert!(!screen.playing());
    assert_eq!(
        screen.board,
        Board::of(&app.world().resource::<GameWorld>().0)
    );
}

/// A foe nobody may kill: the Kill button does nothing, and the words say why.
#[test]
fn nobody_kills_the_one_the_story_spares() {
    let (mut app, foe) = fight_app();
    {
        let mut game = app.world_mut().resource_mut::<GameWorld>();
        let sheet = game.0.people[foe.index()].sheet.as_mut().unwrap();
        sheet.health = 1;
    }
    for command in [Command::BeginFight { person: foe }, Command::AutoResolve] {
        app.world_mut().write_message(GameCommand(command));
        app.update();
        app.update();
    }
    let mut world = app.world().resource::<GameWorld>().0.clone();
    let mut screen = app.world().resource::<FightScreen>().clone();
    let mut book = app.world().resource::<PlanBook>().clone();
    screen.skip();
    let due = fate_due(&world).unwrap();
    let kill = FightButton::Fate(Fate::Kill);
    assert!(!spared_by_the_story(&world));
    assert!(press_command(kill, &world, &mut screen, &mut book).is_some());
    let person = world.fight.as_ref().unwrap().person_of(due).unwrap();
    world
        .essential
        .insert(world.person(person).unwrap().key.clone());
    assert!(spared_by_the_story(&world));
    assert_eq!(press_command(kill, &world, &mut screen, &mut book), None);
}

/// Someone whose kin the player murdered says so before the first blow, and
/// the button that pays them is there only as long as they would take it.
#[test]
fn they_mean_to_kill_you_is_said_until_the_first_round() {
    use varif_core::vengeance::THEY_MEAN_TO_KILL;
    use varif_core::{CrimeId, CrimeStatus};
    let (mut app, foe) = fight_app();
    let begin = |app: &mut App| {
        app.world_mut()
            .write_message(GameCommand(Command::BeginFight { person: foe }));
        app.update();
        app.update();
    };
    let shown = |world: &VarifWorld, app: &App| {
        let screen = app.world().resource::<FightScreen>();
        let book = app.world().resource::<PlanBook>();
        let said = field::status_line(world, screen, book).starts_with(THEY_MEAN_TO_KILL);
        let pay = FightButton::Pay.shows(Moment::of(world, screen), world);
        (said, pay)
    };
    {
        // The murder of someone of Bren's own, whose head they were.
        let mut game = app.world_mut().resource_mut::<GameWorld>();
        let world = &mut game.0;
        let faction = world.people[foe.index()].sheet.as_ref().unwrap();
        let faction = faction.primary.clone();
        let head = world.faction(&faction).unwrap().head_role();
        world.crimes.push(varif_core::CrimeRecord {
            id: CrimeId(world.crimes.len() as u32),
            kind: "murder".into(),
            offender: world.player_id().unwrap(),
            victim: None,
            victim_role: Some(head),
            charged_to: None,
            faction,
            place: None,
            at: 0,
            weight: 1,
            status: CrimeStatus::Open,
            served: false,
        });
    }
    begin(&mut app);
    let world = app.world().resource::<GameWorld>().0.clone();
    // The player struck first, and it was a lord: no price.
    assert_eq!(shown(&world, &app), (true, false));

    let mut later = world.clone();
    later.fight.as_mut().unwrap().fight.round = 2;
    assert_eq!(shown(&later, &app), (false, false));

    // They came at the player over one of their Line: the price is asked.
    let mut attacked = world.clone();
    let crime = attacked.crimes.last_mut().unwrap();
    crime.victim_role = None;
    let line = crime.faction.clone();
    let mut factions = attacked.factions.iter_mut();
    factions.find(|f| f.id == line).unwrap().kind = varif_core::FactionKind::Line;
    attacked.fight.as_mut().unwrap().cause =
        varif_core::combat::FightCause::TooHostileToTalk { person: foe };
    assert_eq!(shown(&attacked, &app), (true, true));
    let mut screen = app.world().resource::<FightScreen>().clone();
    let mut book = app.world().resource::<PlanBook>().clone();
    let command = press_command(FightButton::Pay, &attacked, &mut screen, &mut book);
    assert_eq!(command, Some(Command::PayBloodPrice));
}

#[test]
fn auto_plays_every_round_back_and_then_the_screen_closes() {
    let (mut app, foe) = fight_app();
    app.world_mut()
        .write_message(GameCommand(Command::BeginFight { person: foe }));
    app.update();
    app.update();
    let command = {
        let world = app.world().resource::<GameWorld>().0.clone();
        let mut screen = app.world().resource::<FightScreen>().clone();
        let mut book = app.world().resource::<PlanBook>().clone();
        press_command(FightButton::Auto, &world, &mut screen, &mut book)
    };
    assert_eq!(command, Some(Command::AutoResolve));
    app.world_mut()
        .write_message(GameCommand(Command::AutoResolve));
    app.update();
    // A won fight waits for each fallen foe's fate; leave them all.
    while let Some(fighter) = fate_due(&app.world().resource::<GameWorld>().0) {
        let command = {
            let world = app.world().resource::<GameWorld>().0.clone();
            let mut screen = app.world().resource::<FightScreen>().clone();
            let mut book = app.world().resource::<PlanBook>().clone();
            screen.skip();
            assert_eq!(Moment::of(&world, &screen), Moment::Choosing);
            press_command(
                FightButton::Fate(Fate::Leave),
                &world,
                &mut screen,
                &mut book,
            )
        };
        assert_eq!(
            command,
            Some(Command::ChooseFate {
                fighter,
                fate: Fate::Leave
            })
        );
        app.world_mut().write_message(GameCommand(command.unwrap()));
        app.update();
    }
    assert!(app.world().resource::<GameWorld>().0.fight.is_none());
    let screen = app.world().resource::<FightScreen>();
    assert!(screen.playing());
    assert!(
        screen.board.is_some(),
        "the field stays up for the playback"
    );
    app.world_mut().resource_mut::<FightScreen>().skip();
    app.update();
    assert!(app.world().resource::<FightScreen>().board.is_none());
}
