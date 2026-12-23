use super::*;
use crate::game::testing::{first_leg, messages};
use crate::{GameLog, InsertWorld, VarifGamePlugins, View};
use bevy::input::ButtonState;
use varif_core::CommandError;

/// The whole game at the title of a phone, without a renderer.
fn title_app(view: View) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        VarifGamePlugins { view },
    ))
    .init_resource::<ButtonInput<MouseButton>>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<AccumulatedMouseScroll>()
    .add_message::<bevy::input::mouse::MouseWheel>()
    .init_asset::<Image>()
    .init_asset::<Mesh>()
    .init_asset::<StandardMaterial>()
    .insert_world(first_leg());
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    app
}

/// Past the title, onto the screen.
fn creation_app(view: View) -> App {
    let mut app = title_app(view);
    tap(&mut app, Vec2::new(10.0, 10.0));
    assert_eq!(screen(&app), Some(TitleScreen::Create));
    app
}

fn tap(app: &mut App, at: Vec2) {
    app.world_mut().write_message(PointerGesture::Tap { at });
    app.update();
    app.update();
}

fn screen(app: &App) -> Option<TitleScreen> {
    app.world()
        .get_resource::<State<TitleScreen>>()
        .map(|screen| *screen.get())
}

fn mode(app: &App) -> Mode {
    *app.world().resource::<State<Mode>>().get()
}

fn draft(app: &App) -> &Draft {
    app.world().resource::<Draft>()
}

fn press(app: &mut App, press: Press) {
    app.world_mut().write_message(press);
    app.update();
    app.update();
}

/// Picks the entry called `name` from a list.
fn choose(app: &mut App, field: Field, name: &str) {
    let world = &app.world().resource::<GameWorld>().0;
    let index = entries(world, &draft(app).setup, field)
        .iter()
        .position(|entry| entry.name == name)
        .unwrap_or_else(|| panic!("{field:?} offers no {name}"));
    press(app, Press::Pick(field, index));
}

fn key(app: &mut App, key_code: KeyCode, logical_key: Key, repeat: bool) {
    let text = match &logical_key {
        Key::Character(text) => Some(text.clone()),
        Key::Space => Some(" ".into()),
        // What a real keyboard sends with these.
        Key::Enter => Some("\r".into()),
        Key::Escape => Some("\u{1b}".into()),
        _ => None,
    };
    app.world_mut().write_message(KeyboardInput {
        key_code,
        logical_key,
        state: ButtonState::Pressed,
        text,
        repeat,
        window: Entity::PLACEHOLDER,
    });
    app.update();
    app.update();
}

fn write(app: &mut App, text: &str) {
    for letter in text.chars() {
        let logical = match letter {
            ' ' => Key::Space,
            letter => Key::Character(letter.to_string().into()),
        };
        key(app, KeyCode::KeyA, logical, false);
    }
}

fn clear(app: &mut App) {
    for _ in 0..BACKGROUND_LENGTH {
        app.world_mut().write_message(KeyboardInput {
            key_code: KeyCode::Backspace,
            logical_key: Key::Backspace,
            state: ButtonState::Pressed,
            text: None,
            repeat: true,
            window: Entity::PLACEHOLDER,
        });
    }
    app.update();
}

/// A tap so quick that it ends in the frame it began in still counts as a
/// finger's when it lands, one frame later: a phone asks for the words then.
#[test]
fn a_quick_tap_is_a_fingers() {
    use bevy::input::touch::{touch_screen_input_system, TouchInput, TouchPhase};

    let mut app = title_app(View::TwoD);
    app.init_resource::<Touches>()
        .add_message::<TouchInput>()
        .add_systems(PreUpdate, touch_screen_input_system);
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        app.world_mut().write_message(TouchInput {
            phase,
            position: Vec2::new(10.0, 10.0),
            window: Entity::PLACEHOLDER,
            force: None,
            id: 1,
        });
    }
    app.update();
    app.update();
    assert!(!app.world().resource::<Touches>().any_just_released());
    assert_eq!(*app.world().resource::<Finger>(), Finger(true));

    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Left);
    app.update();
    assert_eq!(*app.world().resource::<Finger>(), Finger(false));
}

/// Every word on the page.
fn page(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut left = vec![world
        .query_filtered::<Entity, With<CreationPage>>()
        .single(world)
        .unwrap()];
    let mut words = Vec::new();
    while let Some(entity) = left.pop() {
        if let Some(text) = world.get::<Text>(entity) {
            words.push(text.0.clone());
        }
        if let Some(children) = world.get::<Children>(entity) {
            left.extend(children.iter().rev());
        }
    }
    words
}

/// A character made on the screen, in either view, is the player the game
/// starts with, pack and all, and the log rebuilds them.
#[test]
fn a_made_character_sets_out() {
    for view in [View::TwoD, View::ThreeD] {
        let mut app = creation_app(view);
        press(&mut app, Press::Type(Words::Name));
        clear(&mut app);
        write(&mut app, "Ysolde Marr");
        press(&mut app, Press::Type(Words::Background));
        clear(&mut app);
        write(&mut app, "Beekeeper");
        choose(&mut app, Field::Age, "31");
        choose(&mut app, Field::Blood, "Blue");
        choose(&mut app, Field::Heritage, "Vhinhili");
        choose(&mut app, Field::Akstada, "The Raven");
        choose(&mut app, Field::Tongues, "Shentz");
        choose(&mut app, Field::Tongues, "Vinhili");
        choose(&mut app, Field::Secondary, "Ecumenci");
        assert!(!draft(&app).setup.perilous_roads, "off until chosen");
        choose(&mut app, Field::Roads, ROADS[1]);
        press(&mut app, Press::Begin);
        app.update();
        assert_eq!(mode(&app), Mode::Place);
        assert_eq!(screen(&app), None);

        let game = &app.world().resource::<GameWorld>().0;
        assert!(game.perilous_roads);
        let player = game.player().unwrap();
        assert_eq!(player.name, "Ysolde Marr");
        let sheet = player.sheet.as_ref().unwrap();
        assert_eq!(sheet.background, "Beekeeper");
        assert_eq!((sheet.age, sheet.blood), (31, Blood::Blue));
        assert_eq!(sheet.heritage, Heritage::Vhinhili);
        assert_eq!(sheet.akstada, Akstada::Raven);
        assert_eq!(sheet.tongues, [Tongue::Maphlian, Tongue::Vinhili]);
        assert_eq!(sheet.secondary.len(), 1);
        let pack = |world: &VarifWorld| {
            let sheet = world.player().unwrap().sheet.clone();
            sheet.unwrap().inventory
        };
        assert_eq!(pack(game), pack(&first_leg()));
        let again = app.world().resource::<GameLog>().0.replay().unwrap();
        assert!(again.people == game.people);

        // Nothing of the screen is left behind. The 3D view has a sun or
        // moon of its own, which is not the screen's.
        let world = app.world_mut();
        let left = world
            .query_filtered::<(), (
                Or<(With<CreationPanel>, With<DirectionalLight>)>,
                Without<crate::render::view3d::lighting::KeyLight>,
            )>()
            .iter(world)
            .count();
        assert_eq!(left, 0);
    }
}

/// A refused character stays on the screen, with the reason, until it is
/// put right.
#[test]
fn a_refusal_is_shown_and_can_be_put_right() {
    let mut app = creation_app(View::TwoD);
    let people = app.world().resource::<GameWorld>().0.people.clone();
    press(&mut app, Press::Type(Words::Name));
    clear(&mut app);
    press(&mut app, Press::Begin);
    assert_eq!(mode(&app), Mode::Title);
    let shown = |app: &mut App| {
        let world = app.world_mut();
        let mut texts = world.query_filtered::<&Text, With<RefusalText>>();
        texts.single(world).unwrap().0.clone()
    };
    assert_eq!(shown(&mut app), "The character needs a name.");
    assert!(app.world().resource::<GameWorld>().0.people == people);
    assert!(app.world().resource::<GameLog>().0.entries.is_empty());

    press(&mut app, Press::Type(Words::Name));
    write(&mut app, "Orm");
    press(&mut app, Press::Begin);
    app.update();
    assert_eq!(mode(&app), Mode::Place);
    assert!(!messages::<CommandRefused>(&app)
        .iter()
        .any(|CommandRefused(error)| *error == CommandError::JourneyStarted));
}

/// The first faction is never offered as a further one, and only those
/// open to the player are offered at all.
#[test]
fn the_factions_offered_are_the_ones_open_to_the_player() {
    let mut app = creation_app(View::TwoD);
    choose(&mut app, Field::Secondary, "Ecumenci");
    choose(&mut app, Field::Primary, "Ecumenci");
    assert!(draft(&app).setup.secondary.is_empty());
    let game = &app.world().resource::<GameWorld>().0;
    let offered = factions(game, &draft(&app).setup, Field::Secondary);
    assert!(!offered.contains(&draft(&app).setup.primary));
    assert!(!offered.is_empty());
    for id in offered {
        assert!(game.joinable(&id) || id == FactionId::PLAYER);
    }
}

/// Enter and Esc stop the typing first, then set out and go back. A key
/// held since the title does neither.
#[test]
fn enter_and_esc() {
    let mut app = title_app(View::TwoD);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Enter);
    key(&mut app, KeyCode::Enter, Key::Enter, false);
    assert_eq!(screen(&app), Some(TitleScreen::Create));
    key(&mut app, KeyCode::Enter, Key::Enter, true);
    assert_eq!(mode(&app), Mode::Title);

    press(&mut app, Press::Type(Words::Name));
    write(&mut app, "x");
    key(&mut app, KeyCode::Escape, Key::Escape, false);
    assert_eq!(draft(&app).typing, None);
    assert_eq!(draft(&app).setup.name, "The Pylgrymx");
    key(&mut app, KeyCode::Escape, Key::Escape, false);
    assert_eq!(screen(&app), Some(TitleScreen::Front));

    // The choices start over.
    tap(&mut app, Vec2::new(10.0, 10.0));
    assert_eq!(draft(&app).setup.name, "The Pylgrym");
    key(&mut app, KeyCode::Enter, Key::Enter, false);
    app.update();
    assert_eq!(mode(&app), Mode::Place);
}

/// Typing is held to its length, and what is typed never reaches the game.
#[test]
fn typing_has_a_limit_and_stays_on_the_screen() {
    let mut app = creation_app(View::ThreeD);
    press(&mut app, Press::Type(Words::Name));
    write(&mut app, &"v".repeat(NAME_LENGTH));
    assert_eq!(draft(&app).setup.name.chars().count(), NAME_LENGTH);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyV);
    app.update();
    let keys = app.world().resource::<ButtonInput<KeyCode>>();
    assert!(!keys.pressed(KeyCode::KeyV));
}

/// One list is open at a time, and shows what it offers. Picking from a
/// list of one closes it; a list of many stays open.
#[test]
fn lists_open_one_at_a_time() {
    let mut app = creation_app(View::TwoD);
    assert!(!page(&mut app).contains(&"The Wraith".to_string()));
    press(&mut app, Press::Open(Field::Akstada));
    assert!(page(&mut app).contains(&"The Wraith".to_string()));
    press(&mut app, Press::Open(Field::Tongues));
    assert!(!page(&mut app).contains(&"The Wraith".to_string()));
    choose(&mut app, Field::Tongues, "Koloudian");
    assert_eq!(draft(&app).open, Some(Field::Tongues));
    assert!(page(&mut app).contains(&"Shentz, Maphlian, Koloudian".to_string()));
    press(&mut app, Press::Open(Field::Blood));
    choose(&mut app, Field::Blood, "Black");
    assert_eq!(draft(&app).open, None);
}

/// Lays a node out by hand, as no UI layout runs here.
fn lay_out(app: &mut App, entity: Entity, centre: Vec2, size: Vec2, content: Vec2) {
    let mut entity = app.world_mut().entity_mut(entity);
    let mut node = entity.get_mut::<ComputedNode>().unwrap();
    node.size = size;
    node.content_size = content;
    node.inverse_scale_factor = 1.0;
    *entity.get_mut::<UiGlobalTransform>().unwrap() = UiGlobalTransform::from_translation(centre);
    *entity.get_mut::<InheritedVisibility>().unwrap() = InheritedVisibility::VISIBLE;
}

/// A tap presses what it lands on, but not a row scrolled out of the page.
/// A drag scrolls, no further than the end.
#[test]
fn taps_and_drags() {
    let mut app = creation_app(View::TwoD);
    let world = app.world_mut();
    let find = |world: &mut World, wanted: Press| {
        let mut presses = world.query::<(Entity, &Press)>();
        let found = presses.iter(world).find(|(_, press)| **press == wanted);
        found.unwrap().0
    };
    let page = world
        .query_filtered::<Entity, With<CreationPage>>()
        .single(world)
        .unwrap();
    let blood = find(world, Press::Open(Field::Blood));
    let age = find(world, Press::Open(Field::Age));
    let row = Vec2::new(200.0, 40.0);
    let tall = Vec2::new(200.0, 400.0);
    lay_out(
        &mut app,
        page,
        Vec2::new(120.0, 200.0),
        Vec2::new(200.0, 300.0),
        tall,
    );
    lay_out(&mut app, blood, Vec2::new(120.0, 100.0), row, row);
    lay_out(&mut app, age, Vec2::new(120.0, 400.0), row, row);
    tap(&mut app, Vec2::new(120.0, 400.0));
    assert_eq!(draft(&app).open, None);

    app.world_mut().write_message(PointerGesture::Drag {
        by: Vec2::new(0.0, -500.0),
    });
    app.update();
    assert_eq!(app.world().get::<ScrollPosition>(page).unwrap().0.y, 100.0);

    tap(&mut app, Vec2::new(120.0, 100.0));
    assert_eq!(draft(&app).open, Some(Field::Blood));

    let back = find(app.world_mut(), Press::Back);
    lay_out(&mut app, back, Vec2::new(40.0, 600.0), row, row);
    tap(&mut app, Vec2::new(40.0, 600.0));
    assert_eq!(screen(&app), Some(TitleScreen::Front));
    app.update();
    app.update();
    assert_eq!(screen(&app), Some(TitleScreen::Front), "one tap, one press");
}
