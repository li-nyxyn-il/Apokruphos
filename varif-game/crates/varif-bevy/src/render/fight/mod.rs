//! The fight screen (combat spec C4): the planning screen and the playback
//! of each round, as placeholder bevy_ui over whichever view is under it.
//!
//! **Planning.** The field is drawn as a grid of cells. The range bands of
//! the chosen fighter (Engaged, Near, Far) tint the cells around it, and
//! each party fighter's planned path is marked. Below the field, each party
//! fighter has a timeline of the round's 6 sub-steps that says which order
//! runs on each. Tap one of the party to choose them, then tap a cell to
//! move there or a foe to strike it (closing in first when it is out of
//! reach). Defend, Hold, Flee and Yield add those orders; Undo and Clear
//! take them back. Go commits every plan at once ([`Command::SubmitPlans`])
//! and Auto lets the fight play out ([`Command::AutoResolve`]).
//!
//! The preview holds every target still: the enemy's orders are hidden
//! (Decided), so the screen cannot show what will happen, only what the
//! party means to do (combat spec 4.10).
//!
//! **Vengeance.** Someone whose kin or lord the player murdered may kill
//! them. The line along the top says so until the first round is played, and
//! Pay ends the fight when they would take a price
//! ([`Command::PayBloodPrice`]).
//!
//! **Fates.** Once the party has won, each fallen foe waits for the
//! player's choice, one at a time: Kill, Rob, Capture or Leave
//! ([`Command::ChooseFate`], combat spec 7). The fight ends with the last.
//!
//! **Playback.** A played round arrives as events. The screen plays them
//! back one sub-step at a time, sliding each fighter along the cells it
//! entered, with a line saying what happened and a mark over whoever was
//! struck at ([`health`]). Faster and Skip are view settings; the world is
//! already at the end of the round.
//!
//! The screen only reads the world and writes commands. ASSUMPTION: the
//! layout and colours are placeholders for Iyve's art.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::combat::live::Style;
use varif_core::combat::{ActorKey, Cell, Fate, Order, RangeBand, Side, Standing};
use varif_core::text::person_name;
use varif_core::{Command, Event, World as VarifWorld, NOT_BY_YOU};

use super::hud::{BlocksTaps, BUTTON, INK, PANEL};
use crate::game::skirmish::Skirmish;
use crate::game::travel::HudAction;
use crate::game::{CommandRefused, CoreEvent, GameCommand, GameSet, GameWorld, Mode};
use crate::input::PointerGesture;

mod field;
mod health;
mod model;
mod press;

pub use field::*;
pub use health::*;
pub use model::*;
pub use press::*;

/// Keeps the screen in step with the world: queues the beats of each played
/// round, shows the world's field when nothing is playing, and keeps the
/// plans to the round being planned.
fn follow_fight(
    game: Res<GameWorld>,
    mut events: MessageReader<CoreEvent>,
    mut refused: MessageReader<CommandRefused>,
    mut screen: ResMut<FightScreen>,
    mut book: ResMut<PlanBook>,
) {
    // The last blow ends the fight before it is told of.
    let live = game.0.fights_live() || (screen.live && game.0.fight.is_none());
    if screen.live != live {
        screen.live = live;
    }
    let mut played = false;
    for CoreEvent(event) in events.read() {
        match event {
            Event::FightRound { events, .. } if live => screen.tell(events),
            Event::FightRound { round, events, .. } => {
                let Some(start) = screen.tail().cloned() else {
                    continue;
                };
                let round = beats(&start, *round, events);
                screen.queue.extend(round);
                played = true;
            }
            Event::Equipped { person, item, .. } if live => {
                let who = person_name(&game.0, *person);
                screen.say(format!("{who} takes the {item} in hand."));
            }
            Event::FightBegan { .. } => {
                screen.log.clear();
                screen.marks.clear();
            }
            _ => {}
        }
    }
    for CommandRefused(error) in refused.read() {
        if game.0.fight.is_some() {
            book.note = Some(error.to_string());
        }
    }
    if !played && !screen.playing() {
        let board = Board::of(&game.0);
        if screen.board != board {
            screen.board = board;
        }
    }
    if let Some(active) = &game.0.fight {
        book.follow(&active.fight);
    }
}

fn play_beats(time: Res<Time>, mut screen: ResMut<FightScreen>) {
    if !screen.marks.is_empty() {
        screen.age_marks(time.delta_secs());
    }
    if !screen.playing() {
        return;
    }
    let speed = SPEEDS[screen.speed.min(SPEEDS.len() - 1)];
    screen.t += time.delta_secs() * speed / BEAT_SECONDS;
    while screen.t >= 1.0 && screen.playing() {
        let left = screen.t - 1.0;
        screen.finish_beat();
        screen.t = left;
    }
}

// ---- the panel -------------------------------------------------------------------

/// The fight screen's panel, over the whole window.
#[derive(Component)]
pub struct FightPanel;

/// The line along the top: a hint, a refusal or what just happened.
#[derive(Component)]
pub struct FightStatus;

/// The box the field is drawn in.
#[derive(Component)]
pub struct FieldBox;

/// One cell of the field.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldCell(pub Cell);

/// One fighter on the field.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldToken(pub ActorKey);

/// A fighter's health bar.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HealthBar(pub ActorKey);

/// The row of buttons under it all.
#[derive(Component)]
pub struct FightBar;

/// The widest the buttons run in real time, so that they keep to the corner:
/// the orders on one line and the rest on the next.
const LIVE_BAR: f32 = 640.0;

/// The box the timelines are laid out in.
#[derive(Component)]
pub struct TimelineBox;

/// One party fighter's timeline row, its name and its slots.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineRow(pub ActorKey);

/// One sub-step of a timeline: the fighter and the sub-step, 0 to 5.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineSlot(pub ActorKey, pub usize);

/// A button on the fight screen and what it does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FightButton {
    Defend,
    Hold,
    Flee,
    Yield,
    /// Raise a ward against spirits (C7).
    Ward,
    /// Call the name of the next companion tapped, to ward them.
    CallName,
    /// Speak a rite at the next spirit tapped, a kryptid too (C7).
    Rite,
    /// Get down from the horse (C7).
    Dismount,
    Undo,
    Clear,
    /// Commit every plan.
    Go,
    /// Let the fight play out.
    Auto,
    /// Pay the kin of someone the player murdered, before the first blow.
    Pay,
    /// Call off the chase of those who run, in a fight in real time.
    LetGo,
    /// Tell the chosen how to fight, in a fight in real time.
    Tell(Style),
    /// Take the next weapon in hand, in a fight in real time.
    ChangeWeapon,
    /// Open a page while a fight in real time waits.
    Open(HudAction),
    /// Play the rest of the playback at once.
    Skip,
    /// Step the playback speed.
    Faster,
    /// What happens to the fallen foe whose fate is due.
    Fate(Fate),
}

/// What the fight screen is doing, for which buttons show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    Planning,
    Playing,
    /// The party has won and a fallen foe's fate is due.
    Choosing,
    /// A fight in real time goes on.
    Live,
}

impl Moment {
    pub fn of(world: &VarifWorld, screen: &FightScreen) -> Moment {
        if screen.playing() {
            Moment::Playing
        } else if fate_due(world).is_some() {
            Moment::Choosing
        } else if screen.live {
            Moment::Live
        } else {
            Moment::Planning
        }
    }
}

/// True when one of the player's people can be told what to do, in a fight in
/// real time.
pub fn anyone_to_tell(world: &VarifWorld) -> bool {
    let active = world.fight.as_ref();
    active.is_some_and(|active| !Skirmish::default().told(active).is_empty())
}

/// The fallen foe whose fate the player chooses next: the first due.
pub fn fate_due(world: &VarifWorld) -> Option<ActorKey> {
    world.fight.as_ref()?.fates_due.iter().next().copied()
}

/// True when the fate due is an animal's.
fn animal_due(world: &VarifWorld) -> bool {
    let Some(active) = world.fight.as_ref() else {
        return false;
    };
    fate_due(world).is_some_and(|key| active.mobs.contains_key(&key))
}

/// True when the fate due is someone's the party could take captive
/// ([`VarifWorld::can_take_captive`]).
fn could_be_taken(world: &VarifWorld) -> bool {
    let person = fate_due(world).and_then(|key| world.fight.as_ref()?.person_of(key));
    person.is_some_and(|person| world.can_take_captive(person).is_ok())
}

/// True when the fate due is someone's nobody may kill
/// ([`VarifWorld::is_essential`]).
pub fn spared_by_the_story(world: &VarifWorld) -> bool {
    let person = fate_due(world).and_then(|key| world.fight.as_ref()?.person_of(key));
    person.is_some_and(|person| world.is_essential(person))
}

impl FightButton {
    const ALL: [FightButton; 29] = [
        FightButton::Defend,
        FightButton::Hold,
        FightButton::Flee,
        FightButton::Yield,
        FightButton::Ward,
        FightButton::CallName,
        FightButton::Rite,
        FightButton::Dismount,
        FightButton::Undo,
        FightButton::Clear,
        FightButton::Go,
        FightButton::Auto,
        FightButton::Pay,
        FightButton::Tell(Style::Press),
        FightButton::Tell(Style::Close),
        FightButton::Tell(Style::Hold),
        FightButton::Tell(Style::Back),
        FightButton::ChangeWeapon,
        FightButton::Open(HudAction::Pack),
        FightButton::Open(HudAction::Journal),
        FightButton::Open(HudAction::Pylgrym),
        FightButton::Open(HudAction::Settings),
        FightButton::LetGo,
        FightButton::Skip,
        FightButton::Faster,
        FightButton::Fate(Fate::Kill),
        FightButton::Fate(Fate::Rob),
        FightButton::Fate(Fate::Capture),
        FightButton::Fate(Fate::Leave),
    ];

    fn label(self) -> String {
        let words = match self {
            FightButton::Defend => "Defend",
            FightButton::Hold => "Hold",
            FightButton::Flee => "Flee",
            FightButton::Yield => "Yield",
            FightButton::Ward => "Ward",
            FightButton::CallName => "Call name",
            FightButton::Rite => "Rite",
            FightButton::Dismount => "Dismount",
            FightButton::Undo => "Undo",
            FightButton::Clear => "Clear",
            FightButton::Go => "Go",
            FightButton::Auto => "Auto",
            FightButton::Pay => "Pay the blood price",
            FightButton::LetGo => "Let them go",
            FightButton::Skip => "Skip",
            FightButton::Faster => "Faster",
            FightButton::Fate(fate) => fate.name(),
            FightButton::ChangeWeapon => "Z Change weapon",
            FightButton::Open(HudAction::Pack) => "I Packs",
            FightButton::Open(HudAction::Journal) => "J Journal",
            FightButton::Open(HudAction::Settings) => "O Settings",
            // Its key lets go whoever runs.
            FightButton::Open(_) => "Pylgrym",
            // With the key that does the same.
            FightButton::Tell(style) => {
                let key = Style::ALL.iter().position(|other| *other == style);
                return format!("{} {}", key.unwrap_or(0) + 1, style.label());
            }
        };
        words.into()
    }

    /// Whether it shows: the planning buttons while planning, the playback
    /// buttons while playing, the fates while one is due. A beaten animal
    /// can only be killed or left, so Rob and Capture hide for one, and
    /// Capture for someone nobody is free to watch.
    pub fn shows(self, moment: Moment, world: &VarifWorld) -> bool {
        let wanted = match self {
            FightButton::Skip | FightButton::Faster => Moment::Playing,
            FightButton::Fate(_) => Moment::Choosing,
            FightButton::LetGo
            | FightButton::Tell(_)
            | FightButton::ChangeWeapon
            | FightButton::Open(_) => Moment::Live,
            // Before the first blow, however the fight goes.
            FightButton::Pay if moment == Moment::Live => Moment::Live,
            _ => Moment::Planning,
        };
        if wanted != moment {
            return false;
        }
        match self {
            FightButton::Fate(Fate::Rob) => !animal_due(world),
            FightButton::Fate(Fate::Capture) => could_be_taken(world),
            FightButton::Pay => world.kin_price().is_some(),
            FightButton::LetGo => world.may_let_them_go(),
            FightButton::Tell(_) => anyone_to_tell(world),
            FightButton::ChangeWeapon => world.next_weapon(None).is_ok(),
            _ => true,
        }
    }
}

/// The fight screen's own backdrop: it covers the view under it.
const SCREEN: Color = Color::srgb(0.03, 0.03, 0.06);
const PARTY_INK: Color = Color::srgb(0.35, 0.6, 0.95);
const FOE_INK: Color = Color::srgb(0.85, 0.3, 0.25);
const GROUND: Color = Color::srgb(0.24, 0.27, 0.2);
const WALL: Color = Color::srgb(0.08, 0.08, 0.08);
const EXIT: Color = Color::srgb(0.2, 0.36, 0.24);
const ENGAGED: Color = Color::srgb(0.5, 0.4, 0.22);
const NEAR: Color = Color::srgb(0.38, 0.35, 0.22);
const FAR: Color = Color::srgb(0.3, 0.31, 0.21);
const PATH: Color = Color::srgb(0.3, 0.45, 0.6);
const CHOSEN_PATH: Color = Color::srgb(0.45, 0.65, 0.9);
const SLOT: Color = Color::srgb(0.15, 0.15, 0.2);
const SLOT_FILLED: Color = Color::srgb(0.3, 0.26, 0.4);
const CHOSEN_STYLE: Color = Color::srgb(0.2, 0.36, 0.62);
const CHOSEN_ROW: Color = Color::srgba(0.35, 0.6, 0.95, 0.25);

/// The fight screen.
pub struct FightScreenPlugin;

impl Plugin for FightScreenPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerGesture>()
            .init_resource::<FightScreen>()
            .init_resource::<PlanBook>()
            .add_systems(
                OnExit(Mode::Title),
                spawn_panel.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                press_fight
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                follow_fight
                    .in_set(GameSet::Sync)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (
                    play_beats,
                    (show_panel, build_field, build_rows),
                    (
                        size_field,
                        draw_field,
                        draw_timelines,
                        draw_orders,
                        draw_status,
                        draw_health,
                        draw_marks,
                    ),
                )
                    .chain()
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

fn fight_button(button: FightButton) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
            ..default()
        },
        BackgroundColor(BUTTON),
        button,
        children![(
            Text::new(button.label()),
            TextFont::from_font_size(16.0),
            TextColor(INK),
        )],
    )
}

/// The panel, hidden until a fight opens.
fn spawn_panel(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(8.0),
                padding: UiRect::all(Val::Px(8.0)),
                display: Display::None,
                ..default()
            },
            BackgroundColor(SCREEN),
            GlobalZIndex(10),
            DespawnOnEnter(Mode::Title),
            FightPanel,
            BlocksTaps,
            Name::new("Fight screen"),
        ))
        .with_children(|panel| {
            panel.spawn((
                Text::new(""),
                TextFont::from_font_size(16.0),
                TextColor(INK),
                BackgroundColor(PANEL),
                FightStatus,
            ));
            panel.spawn((
                Node {
                    position_type: PositionType::Relative,
                    width: Val::Px(0.0),
                    height: Val::Px(0.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(WALL),
                FieldBox,
            ));
            // Side by side, or the foes underneath where the window is narrow.
            panel
                .spawn((
                    Node {
                        flex_wrap: FlexWrap::Wrap,
                        justify_content: JustifyContent::Center,
                        column_gap: Val::Px(8.0),
                        row_gap: Val::Px(4.0),
                        max_width: Val::Percent(100.0),
                        padding: UiRect::all(Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(PANEL),
                ))
                .with_children(|both| {
                    both.spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(2.0),
                            max_width: Val::Percent(100.0),
                            ..default()
                        },
                        TimelineBox,
                    ));
                    both.spawn((
                        Node {
                            flex_wrap: FlexWrap::Wrap,
                            align_content: AlignContent::FlexStart,
                            column_gap: Val::Px(10.0),
                            row_gap: Val::Px(4.0),
                            // Two abreast, or one where that fits beside.
                            flex_basis: Val::Px(HEALTH_WIDTH),
                            min_width: Val::Px(HEALTH_WIDTH),
                            flex_grow: 1.0,
                            max_width: Val::Px(2.0 * HEALTH_WIDTH + 10.0),
                            padding: UiRect::vertical(Val::Px(2.0)),
                            ..default()
                        },
                        FoeBox,
                    ));
                });
            panel
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        flex_wrap: FlexWrap::Wrap,
                        justify_content: JustifyContent::Center,
                        column_gap: Val::Px(6.0),
                        row_gap: Val::Px(6.0),
                        ..default()
                    },
                    FightBar,
                ))
                .with_children(|bar| {
                    for button in FightButton::ALL {
                        bar.spawn(fight_button(button));
                    }
                });
        });
}

/// The fight panel's own node and colour.
type PanelNodes<'w, 's> = Query<
    'w,
    's,
    (&'static mut Node, &'static mut BackgroundColor),
    (With<FightPanel>, Without<FightButton>, Without<FieldBox>),
>;

/// The field's box, apart from the panel and its buttons.
type FieldNodes<'w, 's> =
    Query<'w, 's, &'static mut Node, (With<FieldBox>, Without<FightPanel>, Without<FightButton>)>;

/// The row the buttons stand in, apart from all of those.
type BarNodes<'w, 's> = Query<
    'w,
    's,
    &'static mut Node,
    (
        With<FightBar>,
        Without<FightPanel>,
        Without<FieldBox>,
        Without<FightButton>,
    ),
>;

/// The panel's buttons, apart from the panel and the field.
type ButtonNodes<'w, 's> = Query<
    'w,
    's,
    (
        &'static FightButton,
        &'static mut Node,
        &'static mut BackgroundColor,
    ),
    (Without<FightPanel>, Without<FieldBox>),
>;

/// Shows the panel while there is a field to show, and the buttons that
/// fit the moment.
fn show_panel(
    game: Res<GameWorld>,
    screen: Res<FightScreen>,
    skirmish: Option<Res<Skirmish>>,
    mut panels: PanelNodes,
    mut fields: FieldNodes,
    mut bars: BarNodes,
    mut buttons: ButtonNodes,
) {
    let display = if screen.board.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    // On the generated ground the 3D view draws the field
    // ([`crate::render::view3d::tactical`]), so the panel shrinks to a bar
    // at the bottom and leaves the ground free to click.
    let on_ground = screen.board.as_ref().is_some_and(|b| b.origin.is_some());
    let (top, background, field) = if on_ground {
        (Val::Auto, Color::NONE, Display::None)
    } else {
        (Val::Px(0.0), SCREEN, Display::Flex)
    };
    // In real time the player stands in the middle of the view: it keeps to
    // the corner.
    let (right, align) = if screen.live {
        (Val::Auto, AlignItems::FlexStart)
    } else {
        (Val::Px(0.0), AlignItems::Center)
    };
    let (widest, justify) = if screen.live {
        (Val::Px(LIVE_BAR), JustifyContent::FlexStart)
    } else {
        (Val::Auto, JustifyContent::Center)
    };
    for mut node in &mut bars {
        if (node.max_width, node.justify_content) != (widest, justify) {
            (node.max_width, node.justify_content) = (widest, justify);
        }
    }
    for (mut node, mut colour) in &mut panels {
        if (node.right, node.align_items) != (right, align) {
            (node.right, node.align_items) = (right, align);
        }
        if node.display != display {
            node.display = display;
        }
        if node.top != top {
            node.top = top;
        }
        if colour.0 != background {
            colour.0 = background;
        }
    }
    for mut node in &mut fields {
        if node.display != field {
            node.display = field;
        }
    }
    let moment = Moment::of(&game.0, &screen);
    let barred = spared_by_the_story(&game.0);
    // How those the player's orders go to fight now.
    let styles: Vec<Style> = (|| {
        let active = game.0.fight.as_ref()?;
        let bodies = &active.live.as_ref()?.bodies;
        let told = skirmish.as_ref()?.told(active);
        Some(told.iter().map(|key| bodies[key].orders.style).collect())
    })()
    .unwrap_or_default();
    for (button, mut node, mut colour) in &mut buttons {
        // Greyed out, not hidden, so that the words beside it make sense.
        let fill = if barred && *button == FightButton::Fate(Fate::Kill) {
            SLOT
        } else if matches!(button, FightButton::Tell(style) if styles.contains(style)) {
            CHOSEN_STYLE
        } else {
            BUTTON
        };
        if colour.0 != fill {
            colour.0 = fill;
        }
        let display = if button.shows(moment, &game.0) {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}

#[cfg(test)]
mod tests;
