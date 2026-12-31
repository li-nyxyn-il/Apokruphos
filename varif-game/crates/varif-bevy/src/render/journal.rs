//! The quest journal's screen: every quest the player knows of, with what
//! was written on the way, what to do now, and which objectives are done
//! ([`varif_core::World::journal`]). J or the HUD's button opens it; J, Esc
//! or its Close button closes it.
//!
//! While it is open it has the keys and the pointer to itself
//! ([`hold_the_input`], [`PageGesture`]), so scrolling a page never moves
//! the map behind it. It only reads the world.
//!
//! PLACEHOLDER styling: plain text on a dark page.

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::JournalQuest;

use super::hud::{BlocksTaps, BUTTON, INK};
use super::pylgrym::PYLGRYM_KEY;
use crate::game::travel::{
    perform_actions, HudAction, JournalOpen, PackOpen, PartyPageOpen, PylgrymOpen, SettingsOpen,
};
use crate::game::{GameSet, GameWorld, Mode};
use crate::input::PageGesture;

/// The key that opens and closes the packs ([`super::trade`]).
pub const PACK_KEY: KeyCode = KeyCode::KeyI;

/// The key that opens and closes the settings ([`super::settings_page`]).
pub const SETTINGS_KEY: KeyCode = KeyCode::KeyO;

/// The key that opens and closes the journal.
pub const JOURNAL_KEY: KeyCode = KeyCode::KeyJ;

/// What the journal says when there is nothing in it.
pub const NO_QUESTS: &str = "No quests yet.";

/// The widest the text runs, in logical pixels. PLACEHOLDER.
const PAGE_WIDTH: f32 = 640.0;

/// How fast a held arrow key scrolls, in logical pixels a second.
/// PLACEHOLDER.
pub(super) const KEY_SCROLL: f32 = 600.0;

/// The page behind the text. PLACEHOLDER.
pub(super) const PAGE: Color = Color::srgb(0.02, 0.02, 0.06);
/// Headings, dates and quest summaries. PLACEHOLDER.
pub(super) const DIM: Color = Color::srgb(0.66, 0.6, 0.48);

/// Keys that keep working behind the journal: the readouts, the dev menu,
/// and saving and loading.
pub(super) const FREE_KEYS: [KeyCode; 5] = [
    KeyCode::F1,
    KeyCode::F3,
    KeyCode::F5,
    KeyCode::F9,
    KeyCode::Backquote,
];

/// The whole journal, over everything but the readout and the cursor.
#[derive(Component)]
pub struct JournalPanel;

/// The scrolled part of it.
#[derive(Component)]
#[require(PageScroll)]
pub struct JournalPage;

/// The scrolled part of a page such as the journal or the packs, which the
/// wheel, a drag and the arrow keys move.
#[derive(Component, Default)]
pub struct PageScroll;

/// Its Close button.
#[derive(Component)]
pub struct JournalClose;

/// The held keys taken from the game this frame.
#[derive(Resource, Default)]
struct HeldKeys(Vec<KeyCode>);

/// How a line of the journal looks.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStyle {
    /// "Open" and "Finished".
    Section,
    /// A quest's name.
    Title,
    /// The quest's summary, how it ended, or the date of an entry.
    Note,
    /// An entry, or what to do now.
    Body,
}

impl LineStyle {
    /// The font size, the colour and the space above, in logical pixels.
    /// PLACEHOLDER.
    fn look(self) -> (f32, Color, f32) {
        match self {
            LineStyle::Section => (14.0, DIM, 18.0),
            LineStyle::Title => (20.0, INK, 12.0),
            LineStyle::Note => (14.0, DIM, 4.0),
            LineStyle::Body => (16.0, INK, 4.0),
        }
    }
}

/// The journal's text, top to bottom. `quests` has the open ones first, as
/// [`varif_core::World::journal`] gives them.
pub fn journal_lines(quests: &[JournalQuest]) -> Vec<(LineStyle, String)> {
    if quests.is_empty() {
        return vec![(LineStyle::Body, NO_QUESTS.to_string())];
    }
    let mut lines = Vec::new();
    let mut section = "";
    for quest in quests {
        let its_section = match quest.outcome {
            None => "Open",
            Some(_) => "Finished",
        };
        if section != its_section {
            section = its_section;
            lines.push((LineStyle::Section, section.to_string()));
        }
        lines.push((LineStyle::Title, quest.title.clone()));
        if !quest.summary.is_empty() {
            lines.push((LineStyle::Note, quest.summary.clone()));
        }
        for entry in &quest.lines {
            lines.push((LineStyle::Note, entry.date.to_string()));
            lines.push((LineStyle::Body, entry.text.clone()));
        }
        if let Some(objective) = &quest.objective {
            lines.push((LineStyle::Body, format!("Now: {objective}")));
        }
        for objective in &quest.objectives {
            // Plain brackets, as Bevy's built-in font has no tick.
            let tick = if objective.done { "[x]" } else { "[ ]" };
            let optional = if objective.optional {
                " (optional)"
            } else {
                ""
            };
            lines.push((
                LineStyle::Body,
                format!("{tick} {}{optional}", objective.text),
            ));
        }
        if let Some(outcome) = &quest.outcome {
            lines.push((LineStyle::Note, format!("Outcome: {}", outcome.name())));
        }
    }
    lines
}

/// The journal's screen.
pub struct JournalPlugin;

impl Plugin for JournalPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<JournalOpen>()
            .init_resource::<PylgrymOpen>()
            .init_resource::<PackOpen>()
            .init_resource::<SettingsOpen>()
            .init_resource::<HeldKeys>()
            .add_message::<HudAction>()
            .add_message::<PageGesture>()
            .add_systems(
                OnExit(Mode::Title),
                spawn_journal.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                hold_the_input
                    .before(GameSet::Input)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(Update, give_keys_back.after(GameSet::Presentation))
            .add_systems(
                Update,
                use_journal_gestures
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .before(perform_actions),
            )
            .add_systems(
                Update,
                show_journal
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

fn spawn_journal(mut commands: Commands) {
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
            // Clear of the dev menu's button in the top corner, which on a phone
            // would sit on Close.
            padding: UiRect::all(Val::Px(12.0)).with_top(Val::Px(30.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PAGE),
        // Above the HUD, below the FPS readout and the cursor.
        GlobalZIndex(20),
        DespawnOnEnter(Mode::Title),
        JournalPanel,
        BlocksTaps,
        Name::new("Journal"),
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
                    (
                        Text::new("Journal"),
                        TextFont::from_font_size(24.0),
                        TextColor(INK),
                    ),
                    (
                        Node {
                            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                            ..default()
                        },
                        BackgroundColor(BUTTON),
                        JournalClose,
                        children![(
                            Text::new("Close"),
                            TextFont::from_font_size(16.0),
                            TextColor(INK),
                        )],
                    ),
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
                JournalPage,
            ),
        ],
    ));
}

/// How far down the page can go, in logical pixels.
pub(super) fn furthest(page: &ComputedNode) -> f32 {
    ((page.content_size.y - page.size.y) * page.inverse_scale_factor).max(0.0)
}

/// The keys, the mouse buttons and the wheel, which [`hold_the_input`]
/// takes from the game while the journal is open.
#[derive(SystemParam)]
struct HeldInput<'w> {
    keys: Option<ResMut<'w, ButtonInput<KeyCode>>>,
    buttons: Option<ResMut<'w, ButtonInput<MouseButton>>>,
    wheel: Option<ResMut<'w, AccumulatedMouseScroll>>,
}

/// What the journal sends on: HUD actions and page gestures.
#[derive(SystemParam)]
struct JournalOut<'w> {
    actions: MessageWriter<'w, HudAction>,
    gestures: MessageWriter<'w, PageGesture>,
}

/// The pages that take the input while they are open, and the game behind them.
#[derive(SystemParam)]
struct HeldPages<'w> {
    open: Res<'w, JournalOpen>,
    pylgrym: Res<'w, PylgrymOpen>,
    pack: Res<'w, PackOpen>,
    settings: Res<'w, SettingsOpen>,
    party: Option<Res<'w, PartyPageOpen>>,
    game: Option<Res<'w, GameWorld>>,
}

/// Reads the keys of the journal, the Pylgrym's page, the packs, the settings
/// and the pages of the captives and the dead. While one is open, also takes
/// every other key, the wheel and the right button away from the game, before
/// any system of the game looks at them: the party does not walk and the
/// camera does not turn behind the page.
fn hold_the_input(
    time: Res<Time>,
    held: HeldPages,
    mode: Res<State<Mode>>,
    input: HeldInput,
    mut held_keys: ResMut<HeldKeys>,
    pages: Query<&ComputedNode, With<PageScroll>>,
    out: JournalOut,
) {
    let HeldPages {
        open,
        pylgrym,
        pack,
        settings,
        party,
        game,
    } = held;
    let HeldInput {
        keys,
        buttons,
        wheel,
    } = input;
    let JournalOut {
        mut actions,
        mut gestures,
    } = out;
    if matches!(mode.get(), Mode::Title | Mode::Editor) {
        return;
    }
    let pressed = |key| keys.as_ref().is_some_and(|keys| keys.just_pressed(key));
    if pressed(JOURNAL_KEY) || (open.0 && pressed(KeyCode::Escape)) {
        actions.write(HudAction::Journal);
    }
    // In a fight that key lets go whoever runs.
    let fighting = game.is_some_and(|game| game.0.fights_live());
    if (pressed(PYLGRYM_KEY) && (!fighting || pylgrym.0)) || (pylgrym.0 && pressed(KeyCode::Escape))
    {
        actions.write(HudAction::Pylgrym);
    }
    if pressed(PACK_KEY) || (pack.0.is_some() && pressed(KeyCode::Escape)) {
        actions.write(HudAction::Pack);
    }
    if pressed(SETTINGS_KEY) || (settings.0 && pressed(KeyCode::Escape)) {
        actions.write(HudAction::Settings);
    }
    let party = party.is_some_and(|open| open.0.is_some());
    if party && pressed(KeyCode::Escape) {
        actions.write(HudAction::Captives);
    }
    if !open.0 && !pylgrym.0 && pack.0.is_none() && !settings.0 && !party {
        return;
    }
    if let Some(mut keys) = keys {
        let held = |key| f32::from(u8::from(keys.pressed(key)));
        let tapped = |key| f32::from(u8::from(keys.just_pressed(key)));
        let page = pages
            .iter()
            .map(|page| page.size.y * page.inverse_scale_factor)
            .fold(0.0, f32::max);
        let by =
            (held(KeyCode::ArrowDown) - held(KeyCode::ArrowUp)) * KEY_SCROLL * time.delta_secs()
                + (tapped(KeyCode::PageDown) - tapped(KeyCode::PageUp)) * page * 0.9;
        if by != 0.0 {
            gestures.write(PageGesture::Scroll { by });
        }
        let taken: Vec<KeyCode> = keys
            .get_pressed()
            .chain(keys.get_just_pressed())
            .copied()
            .filter(|key| !FREE_KEYS.contains(key))
            .collect();
        for key in taken {
            if keys.pressed(key) {
                held_keys.0.push(key);
            }
            keys.reset(key);
        }
    }
    if let Some(mut buttons) = buttons {
        buttons.reset(MouseButton::Right);
    }
    if let Some(mut wheel) = wheel {
        wheel.delta = Vec2::ZERO;
    }
}

/// Puts back the keys [`hold_the_input`] took, as held but not newly
/// pressed, once the game has had its look. Without this a key held down
/// would count as pressed anew each time the system repeats it.
fn give_keys_back(keys: Option<ResMut<ButtonInput<KeyCode>>>, mut held_keys: ResMut<HeldKeys>) {
    let Some(mut keys) = keys.filter(|_| !held_keys.0.is_empty()) else {
        return;
    };
    for key in held_keys.0.drain(..) {
        keys.press(key);
        keys.clear_just_pressed(key);
    }
}

/// Scrolls the open page, and closes the journal on a tap on Close.
fn use_journal_gestures(
    mut gestures: MessageReader<PageGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    close: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<JournalClose>>,
    mut pages: Query<(&ComputedNode, &mut ScrollPosition), With<PageScroll>>,
    mut actions: MessageWriter<HudAction>,
) {
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    for gesture in gestures.read() {
        match *gesture {
            PageGesture::Tap { at } => {
                let on_close = close.iter().any(|(node, transform, visible)| {
                    visible.get() && node.contains_point(*transform, at * scale)
                });
                if on_close {
                    actions.write(HudAction::Journal);
                }
            }
            PageGesture::Scroll { by } => {
                for (node, mut scroll) in &mut pages {
                    let to = (scroll.0.y + by).clamp(0.0, furthest(node));
                    if scroll.0.y != to {
                        scroll.0.y = to;
                    }
                }
            }
        }
    }
}

/// Shows the journal while it is open, from the top each time it opens, and
/// writes it out again when what it says has changed.
fn show_journal(
    mut commands: Commands,
    game: Res<GameWorld>,
    open: Res<JournalOpen>,
    added: Query<(), Added<JournalPanel>>,
    mut shown: Local<Option<Vec<JournalQuest>>>,
    mut panels: Query<&mut Node, With<JournalPanel>>,
    mut pages: Query<(Entity, &mut ScrollPosition), With<JournalPage>>,
) {
    if open.is_changed() || !added.is_empty() {
        let display = if open.0 { Display::Flex } else { Display::None };
        for mut node in &mut panels {
            node.display = display;
        }
        for (_, mut scroll) in &mut pages {
            scroll.0 = Vec2::ZERO;
        }
    }
    if !added.is_empty() {
        *shown = None;
    }
    if !open.0 || !(open.is_changed() || game.is_changed() || shown.is_none()) {
        return;
    }
    let quests = game.0.journal();
    if shown.as_ref() == Some(&quests) {
        return;
    }
    for (page, _) in &pages {
        commands
            .entity(page)
            .despawn_related::<Children>()
            .with_children(|page| {
                for (style, words) in journal_lines(&quests) {
                    let (size, colour, above) = style.look();
                    page.spawn((
                        Node {
                            margin: UiRect::top(Val::Px(above)),
                            // Long journals scroll; they are not squeezed.
                            flex_shrink: 0.0,
                            ..default()
                        },
                        Text::new(words),
                        TextFont::from_font_size(size),
                        TextColor(colour),
                        style,
                    ));
                }
            });
    }
    *shown = Some(quests);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::messages;
    use crate::input::PointerGesture;
    use crate::render::hud::HudButton;
    use crate::{InsertWorld, VarifGamePlugins, View};
    use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::WindowResolution;
    use std::time::Duration;
    use varif_core::{load_quests, Command, TimeMode, World as VarifWorld};

    /// Two open quests and one that ends when a flag is set.
    const QUESTS: [(&str, &str); 2] = [
        (
            "bell",
            r#"(
    key: "bell", name: "The Cracked Bell", kind: Side,
    summary: "A bell that will not ring.", start: AtStart, first: "look",
    stages: [
        (key: "look", journal: "The bell is cracked.", objective: "Find out who cracked it.",
            objectives: [
                (key: "ask", text: "Ask the ringer.", trigger: When(Flag("asked"))),
                (key: "climb", text: "Climb the tower.", trigger: Manual, optional: true),
            ],
            exits: [(trigger: Manual, to: "look")]),
    ],
)"#,
        ),
        (
            "ledger",
            r#"(
    key: "ledger", name: "The Ledger", kind: Side, start: AtStart, first: "choose",
    stages: [
        (key: "choose", journal: "Someone wants a ledger burned.", exits: [(trigger: When(Flag("burned")), to: "burned")]),
        (key: "burned", journal: "I burned it.", ending: Some(Other("burned the ledger"))),
    ],
)"#,
        ),
    ];

    fn world_with_quests() -> VarifWorld {
        let mut world = crate::game::testing::first_leg();
        let files = QUESTS.map(|(key, text)| (key.to_string(), text.to_string()));
        load_quests(&mut world, &files).unwrap();
        world
    }

    /// The whole game past the title, without a renderer.
    fn journal_app(view: View, world: VarifWorld) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            VarifGamePlugins { view },
        ))
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<AccumulatedMouseScroll>()
        .add_message::<MouseWheel>()
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )))
        .insert_world(world);
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(360, 640).with_scale_factor_override(1.0),
                ..default()
            },
            PrimaryWindow,
        ));
        app.update();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        for _ in 0..4 {
            app.update();
        }
        app
    }

    fn keys(app: &mut App) -> Mut<'_, ButtonInput<KeyCode>> {
        app.world_mut().resource_mut::<ButtonInput<KeyCode>>()
    }

    /// Presses and releases a key, with a frame for each.
    fn press(app: &mut App, key: KeyCode) {
        keys(app).press(key);
        app.update();
        keys(app).clear();
        keys(app).release(key);
        app.update();
        keys(app).clear();
    }

    fn is_open(app: &mut App) -> bool {
        let open = app.world().resource::<JournalOpen>().0;
        let world = app.world_mut();
        let panel = world
            .query_filtered::<&Node, With<JournalPanel>>()
            .single(world)
            .unwrap();
        assert_eq!(panel.display != Display::None, open, "the panel follows");
        open
    }

    /// The page's lines, top to bottom.
    fn page(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let lines = world
            .query_filtered::<&Children, With<JournalPage>>()
            .single(world)
            .unwrap()
            .to_vec();
        lines
            .into_iter()
            .map(|line| world.entity(line).get::<Text>().unwrap().0.clone())
            .collect()
    }

    /// Lays a node out by hand, as no UI layout runs here.
    fn lay_out<C: Component>(app: &mut App, centre: Vec2, size: Vec2, content: Vec2) {
        let world = app.world_mut();
        let entity = world
            .query_filtered::<Entity, With<C>>()
            .single(world)
            .unwrap();
        let mut entity = world.entity_mut(entity);
        let mut node = entity.get_mut::<ComputedNode>().unwrap();
        node.size = size;
        node.content_size = content;
        node.inverse_scale_factor = 1.0;
        *entity.get_mut::<UiGlobalTransform>().unwrap() =
            UiGlobalTransform::from_translation(centre);
        *entity.get_mut::<InheritedVisibility>().unwrap() = InheritedVisibility::VISIBLE;
    }

    fn scrolled(app: &mut App) -> f32 {
        let world = app.world_mut();
        world
            .query_filtered::<&ScrollPosition, With<JournalPage>>()
            .single(world)
            .unwrap()
            .0
            .y
    }

    /// J opens and closes the journal, Esc only closes it, and the HUD's
    /// button opens it. The bar offers nothing meanwhile.
    #[test]
    fn j_the_button_and_esc_open_and_close_it() {
        let mut app = journal_app(View::TwoD, world_with_quests());
        assert!(!is_open(&mut app));
        press(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
        press(&mut app, KeyCode::KeyJ);
        assert!(is_open(&mut app));
        let world = app.world_mut();
        let bar = world
            .query::<(&HudButton, &Node)>()
            .iter(world)
            .filter(|(_, node)| node.display != Display::None)
            .count();
        assert_eq!(bar, 0);
        press(&mut app, KeyCode::KeyJ);
        assert!(!is_open(&mut app));

        app.world_mut().write_message(HudAction::Journal);
        app.update();
        assert!(is_open(&mut app));
        press(&mut app, KeyCode::Escape);
        assert!(!is_open(&mut app));
    }

    /// I opens and closes the packs, Esc closes them, and only one of the
    /// two pages is open at a time.
    #[test]
    fn i_opens_the_packs_but_not_over_the_journal() {
        let mut app = journal_app(View::TwoD, world_with_quests());
        let packs = |app: &App| app.world().resource::<PackOpen>().0.is_some();
        press(&mut app, PACK_KEY);
        assert!(packs(&app));
        press(&mut app, JOURNAL_KEY);
        assert!(packs(&app) && !is_open(&mut app));
        press(&mut app, KeyCode::Escape);
        assert!(!packs(&app));
        press(&mut app, PACK_KEY);
        press(&mut app, PACK_KEY);
        assert!(!packs(&app));
        press(&mut app, JOURNAL_KEY);
        press(&mut app, PACK_KEY);
        assert!(is_open(&mut app) && !packs(&app));
    }

    /// Holding J opens the journal once, although the system repeats a held
    /// key.
    #[test]
    fn a_held_j_does_not_flicker() {
        let mut app = journal_app(View::TwoD, world_with_quests());
        for _ in 0..5 {
            keys(&mut app).press(KeyCode::KeyJ);
            app.update();
            assert!(is_open(&mut app));
            keys(&mut app).clear();
        }
    }

    #[test]
    fn with_no_quests_it_says_so() {
        let mut app = journal_app(View::TwoD, crate::game::testing::first_leg());
        press(&mut app, KeyCode::KeyJ);
        assert_eq!(page(&mut app), [NO_QUESTS]);
    }

    /// The page has open quests, then finished ones, each with its dated
    /// entries, and follows the world while it is open.
    #[test]
    fn it_lists_open_quests_then_finished_ones() {
        let mut app = journal_app(View::TwoD, world_with_quests());
        press(&mut app, KeyCode::KeyJ);
        let today = app.world().resource::<GameWorld>().0.date.to_string();
        let bell = [
            "The Cracked Bell",
            "A bell that will not ring.",
            &today,
            "The bell is cracked.",
            "Now: Find out who cracked it.",
        ];
        let ledger = ["The Ledger", &today, "Someone wants a ledger burned."];
        let mut wanted = vec!["Open"];
        wanted.extend(bell);
        wanted.extend(["[ ] Ask the ringer.", "[ ] Climb the tower. (optional)"]);
        wanted.extend(ledger);
        assert_eq!(page(&mut app), wanted);

        let mut game = app.world_mut().resource_mut::<GameWorld>();
        game.0.flags.insert("asked".into());
        game.0.flags.insert("burned".into());
        game.0.apply(Command::Step).unwrap();
        app.update();
        let mut wanted = vec!["Open"];
        wanted.extend(bell);
        wanted.extend(["[x] Ask the ringer.", "[ ] Climb the tower. (optional)"]);
        wanted.push("Finished");
        wanted.extend(ledger);
        wanted.extend([&today, "I burned it.", "Outcome: burned the ledger"]);
        assert_eq!(page(&mut app), wanted);
    }

    /// The wheel, a drag and the arrow keys scroll the page, never past its
    /// ends, and it opens at the top again.
    #[test]
    fn it_scrolls_and_stops_at_its_ends() {
        let mut app = journal_app(View::TwoD, world_with_quests());
        press(&mut app, KeyCode::KeyJ);
        let (size, content) = (Vec2::new(336.0, 500.0), Vec2::new(336.0, 700.0));
        lay_out::<JournalPage>(&mut app, Vec2::new(180.0, 350.0), size, content);
        let wheel = |app: &mut App, lines: f32| {
            app.world_mut().write_message(MouseWheel {
                unit: MouseScrollUnit::Line,
                x: 0.0,
                y: lines,
                window: Entity::PLACEHOLDER,
                phase: bevy::input::touch::TouchPhase::Moved,
            });
            app.update();
        };
        wheel(&mut app, -1.0);
        assert_eq!(scrolled(&mut app), crate::input::WHEEL_LINE);
        wheel(&mut app, 5.0);
        assert_eq!(scrolled(&mut app), 0.0);

        keys(&mut app).press(KeyCode::ArrowDown);
        app.update();
        let first = scrolled(&mut app);
        assert!(first > 0.0);
        keys(&mut app).clear();
        app.update();
        assert!(scrolled(&mut app) > first, "a held arrow goes on");
        keys(&mut app).release(KeyCode::ArrowDown);
        wheel(&mut app, -50.0);
        assert_eq!(scrolled(&mut app), 200.0);

        press(&mut app, KeyCode::KeyJ);
        press(&mut app, KeyCode::KeyJ);
        assert_eq!(scrolled(&mut app), 0.0);
    }

    /// A tap on Close closes it. A tap anywhere reaches only the journal,
    /// and the game sees none of the keys, the wheel or the right button.
    #[test]
    fn it_keeps_the_input_to_itself() {
        let mut app = journal_app(View::ThreeD, world_with_quests());
        press(&mut app, KeyCode::KeyJ);
        assert!(is_open(&mut app));
        #[derive(Resource, Default)]
        struct Seen(bool);
        app.init_resource::<Seen>().add_systems(
            Update,
            (|keys: Res<ButtonInput<KeyCode>>,
              buttons: Res<ButtonInput<MouseButton>>,
              wheel: Res<AccumulatedMouseScroll>,
              mut seen: ResMut<Seen>| {
                seen.0 |= keys.get_pressed().next().is_some()
                    || buttons.pressed(MouseButton::Right)
                    || wheel.delta != Vec2::ZERO;
            })
            .in_set(GameSet::Input),
        );
        keys(&mut app).press(KeyCode::KeyW);
        keys(&mut app).press(KeyCode::KeyM);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Right);
        app.world_mut()
            .resource_mut::<AccumulatedMouseScroll>()
            .delta = Vec2::Y;
        app.update();
        assert!(!app.world().resource::<Seen>().0);
        assert!(
            keys(&mut app).pressed(KeyCode::KeyW),
            "W is still held once the journal has had its frame"
        );
        keys(&mut app).reset_all();

        let size = Vec2::new(60.0, 40.0);
        lay_out::<JournalClose>(&mut app, Vec2::new(300.0, 30.0), size, size);
        let tap = |app: &mut App, at: Vec2| {
            let world = app.world_mut();
            let mut windows = world.query::<&mut Window>();
            windows
                .single_mut(world)
                .unwrap()
                .set_cursor_position(Some(at));
            let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
            mouse.press(MouseButton::Left);
            app.update();
            let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            mouse.clear();
            mouse.release(MouseButton::Left);
            app.update();
        };
        tap(&mut app, Vec2::new(100.0, 300.0));
        assert!(is_open(&mut app));
        tap(&mut app, Vec2::new(300.0, 30.0));
        assert!(!is_open(&mut app));
        assert!(messages::<PointerGesture>(&app).is_empty());
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
        tap(&mut app, Vec2::new(100.0, 300.0));
        assert!(!messages::<PointerGesture>(&app).is_empty());
    }

    /// The real-time clock waits while the player reads.
    #[test]
    fn the_clock_waits_while_it_is_open() {
        let mut world = world_with_quests();
        world
            .apply(Command::SetTimeMode {
                mode: TimeMode::RealTime,
            })
            .unwrap();
        let mut app = journal_app(View::TwoD, world);
        let second = |app: &App| {
            let world = &app.world().resource::<GameWorld>().0;
            (world.absolute_minute(), world.second)
        };
        press(&mut app, KeyCode::KeyJ);
        let before = second(&app);
        for _ in 0..30 {
            app.update();
        }
        assert_eq!(second(&app), before);
        press(&mut app, KeyCode::KeyJ);
        for _ in 0..30 {
            app.update();
        }
        assert!(second(&app) > before);
    }

    /// A conversation closes the journal, and it does not open over one.
    #[test]
    fn a_conversation_closes_it() {
        let mut app = journal_app(View::TwoD, world_with_quests());
        press(&mut app, KeyCode::KeyJ);
        let mut game = app.world_mut().resource_mut::<GameWorld>();
        game.0.conversation = game.0.person_by_key("bren");
        assert!(game.0.conversation.is_some());
        app.update();
        assert!(!is_open(&mut app));
        press(&mut app, KeyCode::KeyJ);
        assert!(!is_open(&mut app));
    }
}
