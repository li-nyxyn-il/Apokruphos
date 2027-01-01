//! The settings page of the 3D view: how much of it is drawn
//! ([`crate::settings::Graphics`]), for a machine that cannot keep up with
//! all of it (Casimir, 22 Dec 2026), and how loud each audio bus is
//! ([`crate::settings::AudioSettings`]). O or the HUD's Settings button opens
//! it; O, Esc or its Close button closes it.
//!
//! Each setting is a row of buttons, the chosen one lit. A press takes hold
//! at once, and the page covers only the left of the screen, so the player
//! sees what it changes. While it is open it has the keys and the pointer to
//! itself, like the journal ([`super::journal`]).
//!
//! PLACEHOLDER styling, as the rest of the HUD's.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::hud::{BlocksTaps, BUTTON, INK};
use super::journal::{PageScroll, DIM, PAGE};
use super::view3d::far::{level_reach, FAR_LEVELS};
use super::view3d::meadow::GRASS_REACH;
use super::view3d::stream::VIEW_RADIUS;
use super::view3d::terrain::CELL_METRES;
use super::view3d::woods::{WOODS_REACH, WOODS_TILE_METRES};
use crate::game::travel::{perform_actions, HudAction, SettingsOpen};
use crate::game::{GameSet, Mode};
use crate::input::PageGesture;
use crate::settings::{AudioChoice, GraphicsChoice, Settings, Shadows};
use crate::View;

/// The page's width, in logical pixels. PLACEHOLDER.
const PAGE_WIDTH: f32 = 400.0;

/// The button of the choice that is set. PLACEHOLDER.
const CHOSEN: Color = Color::srgb(0.6, 0.42, 0.16);

/// What the foot of the page says.
const FOOT: &str = "Changes show at once and are kept. F3 shows the frame rate.";

/// The whole page.
#[derive(Component)]
pub struct SettingsPanel;

/// A button on it: a choice, or Close.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsButton(pub HudAction);

/// The number shown for one bus.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct AudioLevel(&'static str);

/// A distance in words: in metres under a kilometre, else in kilometres.
fn distance(metres: f32) -> String {
    if metres < 1_000.0 {
        format!("{metres:.0} m")
    } else {
        format!("{:.0} km", metres / 1_000.0)
    }
}

/// How far the near terrain of `radius` chunks reaches, in metres.
fn near_reach(radius: i32) -> f32 {
    (radius as f32 + 0.5) * varif_core::CHUNK_SIZE as f32 * CELL_METRES
}

/// One setting: its name, what it does, and its choices with their words.
type Row = (&'static str, &'static str, Vec<(GraphicsChoice, String)>);

/// The settings on the page, the one that helps a slow machine most first.
fn rows() -> [Row; 5] {
    let far = |level| {
        (
            GraphicsChoice::FarLevels(level),
            distance(level_reach(level)),
        )
    };
    let near = |radius| {
        (
            GraphicsChoice::NearRadius(radius),
            distance(near_reach(radius)),
        )
    };
    let trees = |tiles: i32| {
        let words = match tiles {
            0 => "Off".to_string(),
            _ => distance(tiles as f32 * WOODS_TILE_METRES),
        };
        (GraphicsChoice::FarTrees(tiles), words)
    };
    let grass = |metres: i32| {
        let words = match metres {
            0 => "Off".to_string(),
            _ => distance(metres as f32),
        };
        (GraphicsChoice::Grass(metres), words)
    };
    let shadows = [
        (Shadows::Off, "Off"),
        (Shadows::Near, "Near"),
        (Shadows::Full, "Full"),
    ];
    [
        (
            "Render distance",
            "How far the land is drawn. Shorter is faster, and haze hides the edge.",
            (1..=FAR_LEVELS).map(far).collect(),
        ),
        (
            "Trees and plants",
            "How far out they are drawn, with the finest ground.",
            (1..=VIEW_RADIUS).map(near).collect(),
        ),
        (
            "Far trees",
            "How far out trees are drawn one by one. Past that, woods are painted on the land.",
            [0, 2, 4, WOODS_REACH].map(trees).into(),
        ),
        (
            "Grass",
            "How far out grass stands up and sways. Shorter is faster.",
            [0, 20, 40, GRASS_REACH].map(grass).into(),
        ),
        (
            "Shadows",
            "Near draws them close to the party only. Off is fastest.",
            shadows
                .map(|(shadows, words)| (GraphicsChoice::Shadows(shadows), words.to_string()))
                .into(),
        ),
    ]
}

/// The settings page, in the 3D view.
pub struct SettingsPagePlugin;

impl Plugin for SettingsPagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SettingsOpen>()
            .init_resource::<Settings>()
            .add_message::<HudAction>()
            .add_message::<PageGesture>()
            .add_systems(
                OnExit(Mode::Title),
                spawn_page.run_if(resource_exists_and_equals(View::ThreeD)),
            )
            .add_systems(
                Update,
                press_page_buttons
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .before(perform_actions),
            )
            .add_systems(Update, show_page.in_set(GameSet::Presentation));
    }
}

fn words(text: impl Into<String>, size: f32, colour: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont::from_font_size(size),
        TextColor(colour),
    )
}

fn button(action: HudAction, text: impl Into<String>) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
            ..default()
        },
        BackgroundColor(BUTTON),
        SettingsButton(action),
        children![words(text, 16.0, INK)],
    )
}

/// Whether fights go in real time.
fn spawn_fight_row(page: &mut ChildSpawnerCommands, column: &Node) {
    page.spawn(column.clone()).with_children(|row| {
        row.spawn(words("Fights", 18.0, INK));
        row.spawn(words(
            "In real time where you stand, with Space to pause, or by rounds as before.",
            14.0,
            DIM,
        ));
        row.spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: Val::Px(6.0),
            row_gap: Val::Px(6.0),
            ..default()
        })
        .with_children(|bar| {
            bar.spawn(button(HudAction::FightsLive(true), "Real time"));
            bar.spawn(button(HudAction::FightsLive(false), "Rounds"));
        });
    });
}

/// Master, Music, Ambience, SFX and Mute, under the graphics rows.
fn spawn_audio_rows(page: &mut ChildSpawnerCommands, column: &Node) {
    let buses = [
        (
            "Master",
            "How loud everything is.",
            AudioChoice::MasterDown,
            AudioChoice::MasterUp,
        ),
        (
            "Music",
            "The title theme, and later other music.",
            AudioChoice::MusicDown,
            AudioChoice::MusicUp,
        ),
        (
            "Ambience",
            "Weather, crowds and the land.",
            AudioChoice::AmbienceDown,
            AudioChoice::AmbienceUp,
        ),
        (
            "SFX",
            "Clicks, blows and other effects.",
            AudioChoice::SfxDown,
            AudioChoice::SfxUp,
        ),
    ];
    for (name, about, down, up) in buses {
        page.spawn(column.clone()).with_children(|row| {
            row.spawn(words(name, 18.0, INK));
            row.spawn(words(about, 14.0, DIM));
            row.spawn(Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                ..default()
            })
            .with_children(|bar| {
                bar.spawn(button(HudAction::Audio(down), "Quieter"));
                bar.spawn((
                    words("0", 16.0, INK),
                    AudioLevel(name),
                    Node {
                        min_width: Val::Px(36.0),
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ));
                bar.spawn(button(HudAction::Audio(up), "Louder"));
            });
        });
    }
    page.spawn(column.clone()).with_children(|row| {
        row.spawn(words("Mute", 18.0, INK));
        row.spawn(words(
            "Silence every bus, or let them play again.",
            14.0,
            DIM,
        ));
        row.spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: Val::Px(6.0),
            row_gap: Val::Px(6.0),
            ..default()
        })
        .with_children(|bar| {
            bar.spawn(button(HudAction::Audio(AudioChoice::Mute(false)), "Off"));
            bar.spawn(button(HudAction::Audio(AudioChoice::Mute(true)), "On"));
        });
    });
}

fn spawn_page(mut commands: Commands) {
    let column = Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(6.0),
        flex_shrink: 0.0,
        ..default()
    };
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(8.0),
                top: Val::Px(8.0),
                width: Val::Px(PAGE_WIDTH),
                max_width: Val::Percent(96.0),
                max_height: Val::Percent(96.0),
                padding: UiRect::all(Val::Px(14.0)),
                row_gap: Val::Px(16.0),
                overflow: Overflow::scroll_y(),
                display: Display::None,
                ..column.clone()
            },
            ScrollPosition::default(),
            PageScroll,
            BackgroundColor(PAGE),
            // Above the HUD, below the FPS readout and the cursor.
            GlobalZIndex(20),
            DespawnOnEnter(Mode::Title),
            SettingsPanel,
            BlocksTaps,
            Name::new("Settings"),
        ))
        .with_children(|page| {
            page.spawn((
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    flex_shrink: 0.0,
                    ..default()
                },
                children![
                    words("Settings", 24.0, INK),
                    button(HudAction::Settings, "Close"),
                ],
            ));
            for (name, about, choices) in rows() {
                page.spawn(column.clone()).with_children(|row| {
                    row.spawn(words(name, 18.0, INK));
                    row.spawn(words(about, 14.0, DIM));
                    row.spawn(Node {
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: Val::Px(6.0),
                        row_gap: Val::Px(6.0),
                        ..default()
                    })
                    .with_children(|bar| {
                        for (choice, text) in choices {
                            bar.spawn(button(HudAction::Choose(choice), text));
                        }
                    });
                });
            }
            spawn_fight_row(page, &column);
            spawn_audio_rows(page, &column);
            page.spawn(words(FOOT, 14.0, DIM));
        });
}

/// A tap on one of the page's buttons presses it.
fn press_page_buttons(
    mut gestures: MessageReader<PageGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(
        &SettingsButton,
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
    )>,
    open: Res<SettingsOpen>,
    mut actions: MessageWriter<HudAction>,
) {
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    for gesture in gestures.read() {
        let (PageGesture::Tap { at }, true) = (gesture, open.0) else {
            continue;
        };
        let pressed = buttons.iter().find(|(_, node, transform, visible)| {
            visible.get() && node.contains_point(**transform, *at * scale)
        });
        if let Some((button, ..)) = pressed {
            actions.write(button.0);
        }
    }
}

/// Shows the page while it is open, with the choices that are set lit.
fn show_page(
    open: Res<SettingsOpen>,
    settings: Res<Settings>,
    added: Query<(), Added<SettingsPanel>>,
    mut panels: Query<&mut Node, With<SettingsPanel>>,
    mut buttons: Query<(&SettingsButton, &mut BackgroundColor)>,
    mut levels: Query<(&AudioLevel, &mut Text)>,
) {
    if !(open.is_changed() || settings.is_changed() || !added.is_empty()) {
        return;
    }
    let display = if open.0 { Display::Flex } else { Display::None };
    for mut node in &mut panels {
        node.display = display;
    }
    let graphics = settings.graphics();
    let audio = settings.audio();
    for (button, mut colour) in &mut buttons {
        let set = match button.0 {
            HudAction::Choose(choice) => choice.applied(graphics) == graphics,
            HudAction::Audio(AudioChoice::Mute(muted)) => muted == audio.muted,
            HudAction::FightsLive(live) => live == settings.fights_live(),
            _ => false,
        };
        colour.set_if_neq(BackgroundColor(if set { CHOSEN } else { BUTTON }));
    }
    for (level, mut text) in &mut levels {
        let value = match level.0 {
            "Master" => audio.master,
            "Music" => audio.music,
            "Ambience" => audio.ambience,
            "SFX" => audio.sfx,
            _ => 0,
        };
        let shown = value.to_string();
        if text.0 != shown {
            text.0 = shown;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::trade::tests::laid_out_app;
    use super::*;
    use crate::game::testing::first_leg;
    use crate::settings::{Graphics, SettingsPath};
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input::ButtonState;

    fn is_open(app: &mut App) -> bool {
        let open = app.world().resource::<SettingsOpen>().0;
        let world = app.world_mut();
        let shown = world
            .query_filtered::<&Node, With<SettingsPanel>>()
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

    /// Where each button was laid out, and whether it is lit.
    fn buttons(app: &mut App) -> Vec<(HudAction, Rect, bool)> {
        let world = app.world_mut();
        world
            .query::<(
                &SettingsButton,
                &ComputedNode,
                &UiGlobalTransform,
                &BackgroundColor,
            )>()
            .iter(world)
            .map(|(button, node, at, colour)| {
                let rect = Rect::from_center_size(at.translation, node.size);
                (button.0, rect, colour.0 == CHOSEN)
            })
            .collect()
    }

    fn tap(app: &mut App, action: HudAction) {
        let (_, rect, _) = *buttons(app).iter().find(|(a, ..)| *a == action).unwrap();
        app.world_mut()
            .write_message(PageGesture::Tap { at: rect.center() });
        for _ in 0..3 {
            app.update();
        }
    }

    /// In the 3D view O opens and closes the page, Esc and Close close it, and
    /// a tap on a choice sets it and lights it. Every button fits beside the
    /// others; the page itself may scroll in a small window.
    #[test]
    fn a_tap_sets_a_choice_and_lights_it() {
        let mut app = laid_out_app(first_leg(), 640, View::ThreeD);
        let file = std::env::temp_dir().join(format!("varif-page-{}.ron", std::process::id()));
        app.insert_resource(SettingsPath(file.clone()));
        assert!(!is_open(&mut app));
        key(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
        key(&mut app, KeyCode::KeyO);
        assert!(is_open(&mut app));
        key(&mut app, KeyCode::KeyJ);
        assert!(is_open(&mut app), "one page at a time");

        let laid_out = buttons(&mut app);
        for (i, (action, rect, _)) in laid_out.iter().enumerate() {
            assert!(
                rect.width() > 0.0 && rect.height() > 0.0,
                "{action:?} at {rect:?}"
            );
            assert!(
                rect.min.x >= 0.0 && rect.max.x <= 640.0,
                "{action:?} at {rect:?}"
            );
            for (other, over, _) in &laid_out[i + 1..] {
                assert!(rect.intersect(*over).is_empty(), "{action:?} on {other:?}");
            }
        }

        let wanted = Graphics {
            far_levels: 3,
            near_radius: 1,
            far_trees: 2,
            grass: 20,
            shadows: Shadows::Off,
        };
        let chosen = [
            GraphicsChoice::FarLevels(3),
            GraphicsChoice::NearRadius(1),
            GraphicsChoice::FarTrees(2),
            GraphicsChoice::Grass(20),
            GraphicsChoice::Shadows(Shadows::Off),
        ]
        .map(HudAction::Choose);
        for choice in chosen {
            tap(&mut app, choice);
        }
        assert_eq!(app.world().resource::<Settings>().graphics(), wanted);
        let lit: Vec<HudAction> = buttons(&mut app)
            .into_iter()
            .filter_map(|(action, _, lit)| lit.then_some(action))
            .collect();
        for choice in chosen {
            assert!(lit.contains(&choice), "{choice:?} lit in {lit:?}");
        }
        assert!(lit.contains(&HudAction::Audio(crate::settings::AudioChoice::Mute(false))));
        assert!(!lit.contains(&HudAction::Audio(crate::settings::AudioChoice::Mute(true))));

        tap(
            &mut app,
            HudAction::Audio(crate::settings::AudioChoice::MusicDown),
        );
        assert_eq!(app.world().resource::<Settings>().audio().music, 65);
        tap(
            &mut app,
            HudAction::Audio(crate::settings::AudioChoice::Mute(true)),
        );
        assert!(app.world().resource::<Settings>().audio().muted);
        let lit: Vec<HudAction> = buttons(&mut app)
            .into_iter()
            .filter_map(|(action, _, lit)| lit.then_some(action))
            .collect();
        assert!(lit.contains(&HudAction::Audio(crate::settings::AudioChoice::Mute(true))));
        assert!(!lit.contains(&HudAction::Audio(crate::settings::AudioChoice::Mute(false))));
        std::fs::remove_file(&file).unwrap();

        tap(&mut app, HudAction::Settings);
        assert!(!is_open(&mut app));
        key(&mut app, KeyCode::KeyO);
        key(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
    }

    /// The 2D view has nothing to set, so no page opens there and holds the
    /// keys.
    #[test]
    fn the_2d_view_has_no_page() {
        let mut app = laid_out_app(first_leg(), 640, View::TwoD);
        key(&mut app, KeyCode::KeyO);
        assert!(!is_open(&mut app));
    }

    #[test]
    fn distances_are_told_in_round_words() {
        let words = |row: usize| -> Vec<String> {
            rows()[row]
                .2
                .iter()
                .map(|(_, words)| words.clone())
                .collect()
        };
        let far = words(0);
        assert_eq!(far[..4], ["512 m", "1 km", "2 km", "4 km"]);
        assert_eq!(far.last().unwrap(), "1049 km");
        assert_eq!(words(1), ["96 m", "160 m", "224 m"]);
        assert_eq!(words(2), ["Off", "512 m", "1 km", "2 km"]);
    }
}
