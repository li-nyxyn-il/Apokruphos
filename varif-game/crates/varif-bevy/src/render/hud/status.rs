//! How the player and the company fare, over the HUD's buttons (Casimir, 31
//! Dec 2026): the Pylgrym's level, health, fatigue and resilience, the three
//! stats that come of those, and how long the company's stores last.
//!
//! With the map held up only the stores show, for planning the way by.
//! PLACEHOLDER look.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{Character, ItemType, World as VarifWorld, BASE_FATIGUE};

use super::{BlocksTaps, INK, PANEL};
use crate::game::level::ActiveBubble;
use crate::game::playback::PlaybackQueue;
use crate::game::travel::{MapOpen, OpenPages, Sighting};
use crate::game::GameWorld;
use crate::render::fight::TRACK;
use crate::render::view3d::stargaze::Stargaze;

/// How wide each bar is when full. PLACEHOLDER.
const BAR_WIDTH: f32 = 100.0;
/// Room for the longest name before a bar.
const NAME_WIDTH: f32 = 92.0;
/// Days of a store, and hundredths of a stat, at which it is told as low.
const LOW_DAYS: u32 = 2;
const LOW_PERCENT: u32 = 25;
/// The ink of what is low and of what has run out. PLACEHOLDER.
const LOW: Color = Color::srgb_u8(0xD6, 0xAA, 0x5C);
const OUT: Color = Color::srgb(0.95, 0.42, 0.36);

/// The whole panel.
#[derive(Component)]
pub struct StatusPanel;

/// The part of it about the player.
#[derive(Component)]
pub struct StatusStats;

/// A stat with a bar.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gauge {
    Health,
    Fatigue,
    Resilience,
}

impl Gauge {
    const ALL: [Gauge; 3] = [Gauge::Health, Gauge::Fatigue, Gauge::Resilience];

    fn name(self) -> &'static str {
        match self {
            Gauge::Health => "Health",
            Gauge::Fatigue => "Fatigue",
            Gauge::Resilience => "Resilience",
        }
    }

    fn colour(self) -> Color {
        match self {
            Gauge::Health => Color::srgb_u8(0xCC, 0x1D, 0x19),
            Gauge::Fatigue => Color::srgb_u8(0x5E, 0x8C, 0x4A),
            Gauge::Resilience => Color::srgb_u8(0x45, 0x6E, 0xC0),
        }
    }

    /// How much `sheet` has of it, and the most it could.
    fn of(self, sheet: &Character) -> (u32, u32) {
        match self {
            Gauge::Health => (sheet.health, sheet.max_health()),
            Gauge::Fatigue => (sheet.fatigue, BASE_FATIGUE),
            Gauge::Resilience => (sheet.resilience, sheet.max_resilience()),
        }
    }
}

/// The filled part of a gauge's bar.
#[derive(Component)]
pub struct GaugeFill(pub Gauge);

/// A piece of the panel's text.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusText {
    /// The level, and any wounds.
    Level,
    Gauge(Gauge),
    /// Vitality, willpower and fortitude.
    Derived,
    Store(ItemType),
    /// How many the stores feed.
    Mouths,
}

/// The stores told of, in order.
const STORES: [ItemType; 3] = [ItemType::Food, ItemType::Water, ItemType::Wood];

impl StatusText {
    /// What it says of `world`, and in what ink.
    fn written(self, world: &VarifWorld, sheet: &Character) -> (String, Color) {
        match self {
            StatusText::Level => {
                let level = format!("Level {}", sheet.level);
                match sheet.wounds.len() {
                    0 => (level, INK),
                    1 => (format!("{level}, 1 wound"), LOW),
                    wounds => (format!("{level}, {wounds} wounds"), LOW),
                }
            }
            StatusText::Gauge(gauge) => {
                let (has, most) = gauge.of(sheet);
                let ink = match u64::from(has) * 100 {
                    0 => OUT,
                    share if share <= u64::from(most) * u64::from(LOW_PERCENT) => LOW,
                    _ => INK,
                };
                (format!("{has}/{most}"), ink)
            }
            StatusText::Derived => (
                format!(
                    "Vitality {}  Willpower {}  Fortitude {}",
                    sheet.vitality(),
                    sheet.willpower(),
                    sheet.fortitude()
                ),
                INK,
            ),
            StatusText::Store(kind) => {
                let stores = world.stores();
                let (name, unit, lasts) = match kind {
                    ItemType::Food => ("Food", "day", stores.food_days),
                    ItemType::Water => ("Water", "day", stores.water_days),
                    _ => ("Wood", "night", stores.fire_nights),
                };
                let ink = match lasts {
                    0 => OUT,
                    1..=LOW_DAYS => LOW,
                    _ => INK,
                };
                let words = match lasts {
                    0 if world.party_holding(kind) == 0 => format!("{name}: none"),
                    0 => format!("{name}: under a {unit}"),
                    1 => format!("{name}: 1 {unit}"),
                    _ => format!("{name}: {lasts} {unit}s"),
                };
                (words, ink)
            }
            StatusText::Mouths => match world.mouths() {
                0 | 1 => ("Supplies for you".to_string(), INK),
                people => (format!("Supplies for {people} people"), INK),
            },
        }
    }
}

fn text(piece: StatusText) -> impl Bundle {
    (
        Text::new(""),
        TextFont::from_font_size(14.0),
        TextColor(INK),
        piece,
    )
}

/// Spawns the panel, hidden until there is something to show.
pub(super) fn spawn_status(parent: &mut ChildSpawnerCommands) {
    let column = Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(2.0),
        ..default()
    };
    parent
        .spawn((
            Node {
                align_self: AlignSelf::FlexStart,
                padding: UiRect::all(Val::Px(6.0)),
                display: Display::None,
                ..column.clone()
            },
            BackgroundColor(PANEL),
            StatusPanel,
            BlocksTaps,
            Name::new("Status"),
        ))
        .with_children(|panel| {
            panel.spawn((column, StatusStats)).with_children(|stats| {
                stats.spawn(text(StatusText::Level));
                for gauge in Gauge::ALL {
                    spawn_gauge(stats, gauge);
                }
                stats.spawn(text(StatusText::Derived));
            });
            panel.spawn(text(StatusText::Mouths));
            panel
                .spawn(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: Val::Px(14.0),
                    ..default()
                })
                .with_children(|stores| {
                    for kind in STORES {
                        stores.spawn(text(StatusText::Store(kind)));
                    }
                });
        });
}

/// The name of a gauge, its bar and its number, on a line.
fn spawn_gauge(stats: &mut ChildSpawnerCommands, gauge: Gauge) {
    stats
        .spawn(Node {
            align_items: AlignItems::Center,
            column_gap: Val::Px(6.0),
            ..default()
        })
        .with_children(|line| {
            line.spawn((
                Node {
                    width: Val::Px(NAME_WIDTH),
                    ..default()
                },
                Text::new(gauge.name()),
                TextFont::from_font_size(14.0),
                TextColor(INK),
            ));
            line.spawn((
                Node {
                    width: Val::Px(BAR_WIDTH),
                    height: Val::Px(9.0),
                    padding: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(TRACK),
            ))
            .with_child((
                Node {
                    height: Val::Percent(100.0),
                    ..default()
                },
                BackgroundColor(gauge.colour()),
                GaugeFill(gauge),
            ));
            line.spawn(text(StatusText::Gauge(gauge)));
        });
}

/// What decides whether the panel shows, and how much of it.
#[derive(SystemParam)]
pub(super) struct StatusState<'w> {
    game: Res<'w, GameWorld>,
    queue: Option<Res<'w, PlaybackQueue>>,
    pages: OpenPages<'w>,
    gaze: Option<Res<'w, Stargaze>>,
    sighting: Option<Res<'w, Sighting>>,
    map_open: Option<Res<'w, MapOpen>>,
    view: Option<Res<'w, crate::View>>,
    bubble: Option<Res<'w, ActiveBubble>>,
}

impl StatusState<'_> {
    /// Hidden behind whatever else has the screen: a conversation, a fight,
    /// which has health of its own, a page, or the player's search of the sky
    /// or the distance.
    fn shows(&self) -> bool {
        let world = &self.game.0;
        world.conversation.is_none()
            && world.fight.is_none()
            && !world.pylgrym_dead()
            && !self.pages.any()
            && !self.gaze.as_ref().is_some_and(|gaze| gaze.is_open())
            && !self.sighting.as_ref().is_some_and(|sighting| sighting.0)
    }

    /// The map is up in the player's hands, and needs the room.
    fn map_held(&self) -> bool {
        self.view.as_deref() == Some(&crate::View::ThreeD)
            && self.map_open.as_ref().is_some_and(|open| open.0)
            && (self.bubble.as_ref()).is_some_and(|bubble| bubble.is_dropped_in())
    }
}

fn show(node: &mut Mut<Node>, shows: bool) {
    let display = if shows { Display::Flex } else { Display::None };
    if node.display != display {
        node.display = display;
    }
}

type Panel = (With<StatusPanel>, Without<StatusStats>, Without<GaugeFill>);
type Stats = (With<StatusStats>, Without<GaugeFill>);

/// Shows the panel and writes it out. While something plays out it keeps to
/// what was so before, as the clock does.
pub(super) fn show_status(
    state: StatusState,
    added: Query<(), Added<StatusPanel>>,
    mut panels: Query<&mut Node, Panel>,
    mut stats: Query<&mut Node, Stats>,
    mut fills: Query<(&GaugeFill, &mut Node)>,
    mut texts: Query<(&StatusText, &mut Text, &mut TextColor)>,
) {
    let world = &state.game.0;
    let sheet = world.player().and_then(|player| player.sheet.as_ref());
    let shows = sheet.is_some() && state.shows();
    for mut node in &mut panels {
        show(&mut node, shows);
    }
    for mut node in &mut stats {
        show(&mut node, !state.map_held());
    }
    let Some(sheet) = sheet.filter(|_| shows) else {
        return;
    };
    let busy = state.queue.as_ref().is_some_and(|queue| queue.0.busy());
    if busy && added.is_empty() {
        return;
    }
    for (fill, mut node) in &mut fills {
        let (has, most) = fill.0.of(sheet);
        let share = has.min(most) as f32 / most.max(1) as f32;
        let width = Val::Percent(100.0 * share);
        if node.width != width {
            node.width = width;
        }
    }
    for (piece, mut text, mut colour) in &mut texts {
        let (words, ink) = piece.written(world, sheet);
        if text.0 != words {
            text.0 = words;
        }
        if colour.0 != ink {
            colour.0 = ink;
        }
    }
}
