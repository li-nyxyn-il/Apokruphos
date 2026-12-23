//! The Pylgrym's page, beside the journal: level and skills, where a point
//! is spent, tales and how far they have got, standings with the nine, and
//! tongues ([`varif_core::World::pylgrym_page`]). L or the HUD's button opens
//! it; L, Esc or its Close button closes it.
//!
//! While it is open it has the keys and the pointer to itself, like the
//! journal ([`super::journal`]).
//!
//! PLACEHOLDER styling: plain text on a dark page, in the journal's colours.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::{PageAct, PageRow, PageSection, TextId};

use super::hud::{BlocksTaps, BUTTON, INK};
use super::journal::{PageScroll, DIM, PAGE};
use crate::game::travel::{perform_actions, HudAction, PylgrymOpen};
use crate::game::{GameSet, GameWorld, Mode};
use crate::input::PageGesture;

/// The key that opens and closes it.
pub const PYLGRYM_KEY: KeyCode = KeyCode::KeyL;

/// The widest the text runs, in logical pixels. PLACEHOLDER.
const PAGE_WIDTH: f32 = 640.0;

/// The text shown in place of the page, while the player reads one.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct Reading(pub Option<TextId>);

/// The whole page.
#[derive(Component)]
pub struct PylgrymPanel;

/// The scrolled part of it.
#[derive(Component)]
#[require(PageScroll)]
pub struct PylgrymPage;

/// A button on it: what a row offers, or Close.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PylgrymButton(pub HudAction);

pub struct PylgrymPlugin;

impl Plugin for PylgrymPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PylgrymOpen>()
            .init_resource::<Reading>()
            .add_message::<HudAction>()
            .add_message::<PageGesture>()
            .add_systems(
                OnExit(Mode::Title),
                spawn_page.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (
                    press_page_buttons
                        .after(crate::input::read_pointer)
                        .before(perform_actions),
                    open_texts.after(perform_actions),
                )
                    .in_set(GameSet::Input),
            )
            .add_systems(
                Update,
                show_page
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

fn words(text: impl Into<String>, size: f32, colour: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont::from_font_size(size),
        TextColor(colour),
    )
}

fn button(action: HudAction, text: &'static str) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(BUTTON),
        PylgrymButton(action),
        children![words(text, 16.0, INK)],
    )
}

fn spawn_page(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            right: Val::Px(0.0),
            top: Val::Px(0.0),
            bottom: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(8.0),
            // Clear of the dev menu's button, as the journal is.
            padding: UiRect::all(Val::Px(12.0)).with_top(Val::Px(30.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PAGE),
        // Above the HUD, below the FPS readout and the cursor.
        GlobalZIndex(20),
        DespawnOnEnter(Mode::Title),
        PylgrymPanel,
        BlocksTaps,
        Name::new("Pylgrym"),
        children![
            (
                Node {
                    width: Val::Percent(100.0),
                    max_width: Val::Px(PAGE_WIDTH),
                    flex_shrink: 0.0,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![
                    words("Pylgrym", 24.0, INK),
                    button(HudAction::Pylgrym, "Close"),
                ],
            ),
            (
                Node {
                    width: Val::Percent(100.0),
                    max_width: Val::Px(PAGE_WIDTH),
                    // The height left over, however long the text is.
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                ScrollPosition::default(),
                PylgrymPage,
            ),
        ],
    ));
}

/// A line of its own, with this much space above it.
fn line(above: f32) -> Node {
    Node {
        margin: UiRect::top(Val::Px(above)),
        // A long page scrolls; it is not squeezed.
        flex_shrink: 0.0,
        ..default()
    }
}

fn write_section(page: &mut ChildSpawnerCommands, section: &PageSection) {
    page.spawn((line(20.0), words(section.title, 20.0, INK)));
    for about in &section.about {
        page.spawn((line(4.0), words(about, 16.0, INK)));
    }
    for row in &section.rows {
        write_row(page, row);
    }
}

/// The name, how it stands and the note, with a button beside them for
/// each thing that can be done.
fn write_row(page: &mut ChildSpawnerCommands, row: &PageRow) {
    page.spawn(Node {
        width: Val::Percent(100.0),
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        column_gap: Val::Px(12.0),
        ..line(10.0)
    })
    .with_children(|line| {
        line.spawn(Node {
            flex_direction: FlexDirection::Column,
            // Long notes wrap and leave the button its room.
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            min_width: Val::Px(0.0),
            row_gap: Val::Px(2.0),
            ..default()
        })
        .with_children(|text| {
            text.spawn(Node {
                width: Val::Percent(100.0),
                justify_content: JustifyContent::SpaceBetween,
                column_gap: Val::Px(12.0),
                ..default()
            })
            .with_children(|head| {
                let name = Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    ..default()
                };
                head.spawn((name, words(&row.name, 16.0, INK)));
                let value = Node {
                    flex_shrink: 0.0,
                    ..default()
                };
                head.spawn((value, words(&row.value, 16.0, INK)));
            });
            if !row.note.is_empty() {
                text.spawn(words(&row.note, 14.0, DIM));
            }
        });
        if row.acts.is_empty() {
            return;
        }
        line.spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            row_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|acts| {
            for act in &row.acts {
                acts.spawn(button(HudAction::OnPage(*act), act.label()));
            }
        });
    });
}

/// A tap on one of the page's buttons presses it.
fn press_page_buttons(
    mut gestures: MessageReader<PageGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(
        &PylgrymButton,
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
    )>,
    // A button scrolled out of sight under the heading is not there to press.
    page: Query<(&ComputedNode, &UiGlobalTransform), With<PylgrymPage>>,
    open: Res<PylgrymOpen>,
    mut actions: MessageWriter<HudAction>,
) {
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    for gesture in gestures.read() {
        let (PageGesture::Tap { at }, true) = (gesture, open.0) else {
            continue;
        };
        let at = *at * scale;
        let in_page = page
            .iter()
            .any(|(node, transform)| node.contains_point(*transform, at));
        let pressed = buttons.iter().find(|(button, node, transform, visible)| {
            visible.get()
                && node.contains_point(**transform, at)
                && in_page == matches!(button.0, HudAction::OnPage(_))
        });
        if let Some((button, ..)) = pressed {
            actions.write(button.0);
        }
    }
}

/// Takes up a text to read and puts it away again. Closing the page does
/// that too.
fn open_texts(
    mut actions: MessageReader<HudAction>,
    open: Res<PylgrymOpen>,
    mut reading: ResMut<Reading>,
) {
    let mut now = reading.0;
    for action in actions.read() {
        match action {
            HudAction::OnPage(PageAct::Read(text)) => now = Some(*text),
            HudAction::OnPage(PageAct::PutAway) => now = None,
            _ => {}
        }
    }
    reading.set_if_neq(Reading(now.filter(|_| open.0)));
}

/// Shows the page while it is open, from the top each time it opens, and
/// writes it out again when what it says has changed.
fn show_page(
    mut commands: Commands,
    game: Res<GameWorld>,
    (open, reading): (Res<PylgrymOpen>, Res<Reading>),
    added: Query<(), Added<PylgrymPanel>>,
    mut shown: Local<Vec<PageSection>>,
    mut panels: Query<&mut Node, With<PylgrymPanel>>,
    mut pages: Query<(Entity, &mut ScrollPosition), With<PylgrymPage>>,
) {
    let turned = open.is_changed() || reading.is_changed();
    if turned || !added.is_empty() {
        let display = if open.0 { Display::Flex } else { Display::None };
        for mut node in &mut panels {
            node.display = display;
        }
        for (_, mut scroll) in &mut pages {
            scroll.0 = Vec2::ZERO;
        }
    }
    if !added.is_empty() {
        shown.clear();
    }
    if !open.0 || !(turned || game.is_changed() || shown.is_empty()) {
        return;
    }
    let text = reading.0.map(|text| game.0.text_page(text));
    let sections = text
        .filter(|page| !page.is_empty())
        .unwrap_or_else(|| game.0.pylgrym_page());
    if *shown == sections {
        return;
    }
    for (page, _) in &pages {
        commands
            .entity(page)
            .despawn_related::<Children>()
            .with_children(|page| {
                for section in &sections {
                    write_section(page, section);
                }
            });
    }
    *shown = sections;
}

#[cfg(test)]
mod tests {
    use super::super::trade::tests::laid_out_app;
    use super::*;
    use crate::game::testing::first_leg;
    use crate::game::travel::JournalOpen;
    use crate::render::hud::HudButton;
    use crate::View;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input::ButtonState;
    use varif_core::{Beyond, Command, DebugCommand, Skill, Tongue, World as VarifWorld, FAVOURED};

    fn is_open(app: &mut App) -> bool {
        let open = app.world().resource::<PylgrymOpen>().0;
        let world = app.world_mut();
        let shown = world
            .query_filtered::<&Node, With<PylgrymPanel>>()
            .iter(world)
            .any(|node| node.display != Display::None);
        assert_eq!(shown, open, "the page follows");
        open
    }

    /// Presses and releases a key, as the keyboard sends it.
    fn key(app: &mut App, key_code: KeyCode) {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key: Key::Dead(None),
                state,
                text: None,
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
            app.update();
            app.update();
        }
    }

    /// Where each of the page's buttons was laid out.
    fn buttons(app: &mut App) -> Vec<(HudAction, Rect)> {
        let world = app.world_mut();
        world
            .query::<(&PylgrymButton, &ComputedNode, &UiGlobalTransform)>()
            .iter(world)
            .map(|(button, node, at)| (button.0, Rect::from_center_size(at.translation, node.size)))
            .collect()
    }

    fn tap(app: &mut App, action: HudAction) {
        let (_, rect) = *buttons(app).iter().find(|(a, _)| *a == action).unwrap();
        app.world_mut()
            .write_message(PageGesture::Tap { at: rect.center() });
        for _ in 0..3 {
            app.update();
        }
    }

    /// Scrolls the page until `action`'s button is in the middle of it.
    fn scroll_to(app: &mut App, action: HudAction) {
        let (_, rect) = *buttons(app).iter().find(|(a, _)| *a == action).unwrap();
        let world = app.world_mut();
        let (mut scroll, at) = world
            .query_filtered::<(&mut ScrollPosition, &UiGlobalTransform), With<PylgrymPage>>()
            .single_mut(world)
            .unwrap();
        scroll.0.y += rect.center().y - at.translation.y;
        app.update();
        app.update();
    }

    /// Everything written on the page, with where it was laid out.
    fn written(app: &mut App) -> Vec<(String, Rect)> {
        let world = app.world_mut();
        let page = world
            .query_filtered::<Entity, With<PylgrymPage>>()
            .single(world)
            .unwrap();
        let mut open = vec![page];
        let mut found = Vec::new();
        while let Some(entity) = open.pop() {
            let entity = world.entity(entity);
            if let Some(text) = entity.get::<Text>() {
                let at = entity.get::<UiGlobalTransform>().unwrap().translation;
                let size = entity.get::<ComputedNode>().unwrap().size;
                found.push((text.0.clone(), Rect::from_center_size(at, size)));
            }
            open.extend(entity.get::<Children>().into_iter().flatten().rev());
        }
        found
    }

    fn at_level(level: u32) -> VarifWorld {
        let mut world = first_leg();
        let id = world.player_id().unwrap();
        world.people[id.index()].sheet.as_mut().unwrap().level = level;
        world
    }

    /// L and the HUD's button open it, L, Esc and Close close it, and no
    /// other page opens over it. It works in both views.
    #[test]
    fn it_opens_and_closes_like_the_journal() {
        for view in [View::TwoD, View::ThreeD] {
            let mut app = laid_out_app(first_leg(), 360, view);
            key(&mut app, KeyCode::Escape);
            assert!(!is_open(&mut app));
            key(&mut app, PYLGRYM_KEY);
            assert!(is_open(&mut app));
            key(&mut app, KeyCode::KeyJ);
            assert!(is_open(&mut app));
            assert!(!app.world().resource::<JournalOpen>().0);
            let world = app.world_mut();
            let bar = world
                .query::<(&HudButton, &Node)>()
                .iter(world)
                .filter(|(_, node)| node.display != Display::None)
                .count();
            assert_eq!(bar, 0);
            key(&mut app, KeyCode::Escape);
            assert!(!is_open(&mut app));
            app.world_mut().write_message(HudAction::Pylgrym);
            app.update();
            app.update();
            assert!(is_open(&mut app));
            tap(&mut app, HudAction::Pylgrym);
            assert!(!is_open(&mut app));
        }
    }

    /// On a narrow phone everything stays inside the window and nothing is
    /// written over anything else.
    #[test]
    fn it_fits_a_phone() {
        let mut world = at_level(12);
        // Half the teachings taken up, the rest only found.
        for (i, beyond) in Beyond::ALL.into_iter().enumerate() {
            let find = DebugCommand::FindTeaching { beyond };
            world.apply(Command::Debug(find)).unwrap();
            if i % 2 == 0 {
                world.apply(Command::Adhere { beyond }).unwrap();
            }
            let standing = FAVOURED;
            let set = DebugCommand::SetFavor { beyond, standing };
            world.apply(Command::Debug(set)).unwrap();
        }
        let text = "stand-in-yhlgori".to_string();
        let find = DebugCommand::FindText { text };
        world.apply(Command::Debug(find)).unwrap();
        // Dark, so that a rite is on offer.
        (world.hour, world.minute) = (0, 0);
        let offered: usize = world
            .pylgrym_page()
            .iter()
            .flat_map(|section| &section.rows)
            .map(|row| row.acts.len())
            .sum();
        assert_eq!(offered, Skill::ALL.len() + Beyond::ALL.len() + 1);
        let mut app = laid_out_app(world, 360, View::TwoD);
        key(&mut app, PYLGRYM_KEY);
        app.update();
        let mut rects = written(&mut app);
        for title in [
            "Level and skills",
            "Tales",
            "The Beyonds",
            "Tongues",
            "Texts",
        ] {
            assert!(rects.iter().any(|(text, _)| text == title), "no {title}");
        }
        let on_page = |(action, _): &(HudAction, Rect)| matches!(action, HudAction::OnPage(_));
        let raises: Vec<_> = buttons(&mut app).into_iter().filter(on_page).collect();
        assert_eq!(raises.len(), offered);
        for (action, rect) in &raises {
            assert!(rect.height() >= 36.0, "{action:?} is too small to tap");
        }
        // A button's own words lie on it.
        rects.retain(|(text, _)| {
            !["Raise", "Adhere", "Profane rite", "Read"].contains(&text.as_str())
        });
        rects.extend(raises.iter().map(|(a, rect)| (format!("{a:?}"), *rect)));
        for (i, (text, rect)) in rects.iter().enumerate() {
            assert!(
                rect.width() > 0.0 && rect.min.x >= 0.0 && rect.max.x <= 360.0,
                "{text:?} at {rect:?}"
            );
            for (other, over) in &rects[i + 1..] {
                let shared = rect.intersect(*over);
                assert!(
                    shared.width() < 1.0 || shared.height() < 1.0,
                    "{text:?} on {other:?}"
                );
            }
        }
    }

    /// "Raise" spends a point and the page says so. With none left, no
    /// button is offered.
    #[test]
    fn a_tap_spends_a_point() {
        let mut app = laid_out_app(at_level(2), 360, View::TwoD);
        key(&mut app, PYLGRYM_KEY);
        app.update();
        tap(&mut app, HudAction::OnPage(PageAct::Raise(Skill::Blade)));
        assert!(is_open(&mut app));
        let world = &app.world().resource::<GameWorld>().0;
        let sheet = world.player().unwrap().sheet.as_ref().unwrap();
        assert_eq!((sheet.skill(Skill::Blade), sheet.skill_points()), (1, 0));
        let texts = written(&mut app);
        assert!(texts.iter().any(|(text, _)| text == "1 of 5"));
        assert!(!texts.iter().any(|(text, _)| text == "Raise"));
    }

    /// A text is read in place of the page, and put away again by its button
    /// or by closing the page.
    #[test]
    fn a_tap_opens_a_text() {
        let mut world = first_leg();
        let text = "stand-in-yhlgori".to_string();
        let find = DebugCommand::FindText { text };
        world.apply(Command::Debug(find)).unwrap();
        let person = world.player_id().unwrap();
        let (tongue, level) = (Tongue::Yhlgori, 3);
        let set = DebugCommand::SetTongue {
            person,
            tongue,
            level,
        };
        world.apply(Command::Debug(set)).unwrap();
        let (id, text) = world.library.texts().next().unwrap();
        let words = world.read_text(text);
        let mut app = laid_out_app(world, 360, View::TwoD);
        key(&mut app, PYLGRYM_KEY);
        app.update();
        let shown = |app: &mut App| {
            let texts = written(app);
            let has = |text: &str| texts.iter().any(|(shown, _)| shown == text);
            (has(&words), has("Level and skills"))
        };
        let read = HudAction::OnPage(PageAct::Read(id));
        assert_eq!(shown(&mut app), (false, true));
        scroll_to(&mut app, read);
        tap(&mut app, read);
        assert_eq!(shown(&mut app), (true, false));
        tap(&mut app, HudAction::OnPage(PageAct::PutAway));
        assert_eq!(shown(&mut app), (false, true));
        scroll_to(&mut app, read);
        tap(&mut app, read);
        key(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
        key(&mut app, PYLGRYM_KEY);
        app.update();
        assert_eq!(shown(&mut app), (false, true));
    }

    /// The page takes up a teaching and performs its rite.
    #[test]
    fn a_tap_takes_up_a_teaching() {
        let beyond = Beyond::Ilys;
        let mut world = first_leg();
        let find = DebugCommand::FindTeaching { beyond };
        world.apply(Command::Debug(find)).unwrap();
        (world.hour, world.minute) = (0, 0);
        let mut app = laid_out_app(world, 360, View::TwoD);
        key(&mut app, PYLGRYM_KEY);
        app.update();
        let standing = |app: &App| {
            let favor = &app.world().resource::<GameWorld>().0.favor;
            (favor.adheres(beyond), favor.standing(beyond))
        };
        let adhere = HudAction::OnPage(PageAct::Adhere(beyond));
        scroll_to(&mut app, adhere);
        tap(&mut app, adhere);
        assert_eq!(standing(&app), (true, 0));
        let rite = HudAction::OnPage(PageAct::Rite(beyond));
        scroll_to(&mut app, rite);
        tap(&mut app, rite);
        assert_eq!(standing(&app), (true, 1));
    }
}
