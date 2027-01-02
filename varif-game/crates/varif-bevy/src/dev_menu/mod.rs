//! DEBUG: the dev menu, an egui window over the game for testing by hand.
//!
//! F1 or the backquote key opens and closes it, and so does the small
//! **DEV** button in the top-right corner (for the phone). Everything it
//! changes goes to the world as a [`Command`], most of them
//! [`Command::Debug`] ([`DebugCommand`]), through the one command stage, so
//! a run that used the menu still replays exactly. The 3D view's lighting
//! switches change only what is drawn, so they send none.
//!
//! Built with the `dev-menu` feature, which is on by default and in the web
//! build. `cargo bevy --no-default-features --features editor` leaves it out.

use bevy::prelude::*;
use bevy_egui::{
    egui, input::EguiWantsInput, EguiContexts, EguiGlobalSettings, EguiPlugin,
    EguiPrimaryContextPass, PrimaryEguiContext,
};
use varif_core::mob::MobId;
use varif_core::{Command, DebugCommand, Event, ItemType, PersonId, PlaceId, SiteId, World};

use crate::game::{CommandRefused, CoreEvent, GameCommand, GameSet, GameWorld, Mode};
use crate::input::PointerShields;
use crate::render::camera::ScreenCamera;

mod combat;
mod items;
mod lighting;
mod models;
mod people;
mod quests;
mod state;
mod time;
mod travel;
mod world;

use {
    combat::combat_tab,
    items::items_tab,
    lighting::{lighting_switches, LightingSwitches},
    models::{model_viewer, ModelViewer},
    people::people_tab,
    quests::quests_tab,
    state::state_tab,
    time::time_tab,
    travel::travel_tab,
    world::world_tab,
};

/// How many lines the menu's log keeps.
const LOG_LINES: usize = 60;

/// Adds the dev menu to the game.
pub struct DevMenuPlugin;

impl Plugin for DevMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DevMenu>()
            .add_systems(Update, record_outcomes.after(GameSet::Command));
        // egui draws with the renderer; a headless app (the tests) has
        // none, so it keeps only the log.
        if !app
            .world()
            .contains_resource::<Assets<bevy::shader::Shader>>()
        {
            return;
        }
        if !app.is_plugin_added::<EguiPlugin>() {
            app.add_plugins(EguiPlugin::default());
        }
        app.insert_resource(EguiGlobalSettings {
            // The context goes on the screen camera, not the pixel canvas's.
            auto_create_primary_context: false,
            // Keys and clicks egui is using do not reach the game.
            enable_absorb_bevy_input_system: true,
            // The quill stays the cursor over the menu too.
            enable_cursor_icon_updates: false,
            ..default()
        })
        .add_systems(
            Update,
            (attach_context, toggle_with_keys, shield_the_pointer).before(GameSet::Input),
        )
        .add_systems(EguiPrimaryContextPass, dev_menu_ui);
    }
}

/// The tabs of the menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    State,
    Time,
    Travel,
    People,
    Items,
    World,
    Quests,
    Combat,
}

impl Tab {
    const ALL: [Tab; 8] = [
        Tab::State,
        Tab::Time,
        Tab::Travel,
        Tab::People,
        Tab::Items,
        Tab::World,
        Tab::Quests,
        Tab::Combat,
    ];

    fn name(self) -> &'static str {
        match self {
            Tab::State => "State",
            Tab::Time => "Time",
            Tab::Travel => "Travel",
            Tab::People => "People",
            Tab::Items => "Items",
            Tab::World => "World",
            Tab::Quests => "Quests",
            Tab::Combat => "Combat",
        }
    }
}

/// What the menu shows and the values typed into it.
#[derive(Resource)]
pub struct DevMenu {
    pub open: bool,
    pub tab: Tab,
    /// What the menu did, and what the world refused, newest last.
    pub log: Vec<String>,
    /// Screen boxes the menu took up last frame, in logical pixels.
    rects: Vec<egui::Rect>,
    // Time.
    year: u32,
    /// Whether `year` has been filled in from the world's clock yet.
    year_set: bool,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    simulate: bool,
    advance_hours: u32,
    // Travel.
    place_filter: String,
    place: Option<PlaceId>,
    site: Option<SiteId>,
    cell: (u32, u32),
    // People and items.
    person_filter: String,
    person: Option<PersonId>,
    stats: Vec<u32>,
    stats_of: Option<PersonId>,
    supply: ItemType,
    supply_count: u32,
    /// Days of stores to give the whole company.
    store_days: u32,
    goods_name: String,
    goods_count: u32,
    // World.
    new_flag: String,
    // Combat.
    mob: Option<MobId>,
    mob_count: u8,
    one_gets_away: bool,
}

impl Default for DevMenu {
    fn default() -> Self {
        DevMenu {
            open: false,
            tab: Tab::default(),
            log: Vec::new(),
            rects: Vec::new(),
            year: 0,
            year_set: false,
            month: 1,
            day: 1,
            hour: 12,
            minute: 0,
            simulate: true,
            advance_hours: 1,
            place_filter: String::new(),
            place: None,
            site: None,
            cell: (0, 0),
            person_filter: String::new(),
            person: None,
            stats: Vec::new(),
            stats_of: None,
            supply: ItemType::Copper,
            supply_count: 10,
            store_days: 5,
            goods_name: String::new(),
            goods_count: 1,
            new_flag: String::new(),
            mob: None,
            mob_count: 1,
            one_gets_away: false,
        }
    }
}

impl DevMenu {
    fn note(&mut self, line: String) {
        self.log.push(line);
        let extra = self.log.len().saturating_sub(LOG_LINES);
        self.log.drain(..extra);
    }
}

/// Puts the egui context on the screen camera once it exists.
fn attach_context(
    mut commands: Commands,
    cameras: Query<Entity, (With<ScreenCamera>, Without<PrimaryEguiContext>)>,
    any: Query<(), With<PrimaryEguiContext>>,
) {
    if !any.is_empty() {
        return;
    }
    if let Some(camera) = cameras.iter().next() {
        commands.entity(camera).insert(PrimaryEguiContext);
    }
}

/// F1 or the backquote key opens and closes the menu.
fn toggle_with_keys(keys: Option<Res<ButtonInput<KeyCode>>>, mut menu: ResMut<DevMenu>) {
    let Some(keys) = keys else {
        return;
    };
    if keys.any_just_pressed([KeyCode::F1, KeyCode::Backquote]) {
        menu.open = !menu.open;
    }
}

/// Tells the pointer which boxes are the menu's, so a tap on the menu is
/// not also a tap on the map behind it.
fn shield_the_pointer(
    menu: Res<DevMenu>,
    wants: Option<Res<EguiWantsInput>>,
    mut shields: ResMut<PointerShields>,
) {
    let rects = menu
        .rects
        .iter()
        .map(|r| Rect::new(r.min.x, r.min.y, r.max.x, r.max.y))
        .collect();
    let busy = wants.is_some_and(|w| w.is_using_pointer() || w.wants_pointer_input());
    let next = PointerShields { rects, busy };
    if *shields != next {
        *shields = next;
    }
}

/// Keeps the menu's own lines, and every refusal, in its log.
fn record_outcomes(
    game: Option<Res<GameWorld>>,
    mut events: MessageReader<CoreEvent>,
    mut refused: MessageReader<CommandRefused>,
    mut menu: ResMut<DevMenu>,
) {
    for CoreEvent(event) in events.read() {
        let line = match event {
            Event::DebugApplied { what } => format!("+ {what}"),
            other => match &game {
                Some(game) if menu.open => varif_core::text::event_line(&game.0, other),
                _ => continue,
            },
        };
        menu.note(line);
    }
    for CommandRefused(error) in refused.read() {
        menu.note(format!("! refused: {error}"));
    }
}

/// The button that opens and closes the menu, and the box it takes up. It is
/// drawn first of all there is in egui.
fn dev_button(ctx: &egui::Context, menu: &mut DevMenu) -> egui::Rect {
    // With nothing in focus, Tab would give it to the first thing drawn, this
    // button, and from then on egui would keep every key from the game. Tab is
    // the game's own until something in the menu has been clicked on.
    ctx.memory_mut(|memory| {
        if memory.focused().is_none() {
            memory.move_focus(egui::FocusDirection::None);
        }
    });
    let shown = egui::Area::new(egui::Id::new("dev_toggle"))
        // Under the compass (or the strategy map's Parchment button) and above
        // the F3 readout, which share the top right corner.
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-6.0, 84.0))
        .show(ctx, |ui| {
            let label = if menu.open { "DEV x" } else { "DEV" };
            let button = egui::Button::new(label).wrap_mode(egui::TextWrapMode::Extend);
            if ui.add(button).clicked() {
                menu.open = !menu.open;
            }
        });
    shown.response.rect
}

fn dev_menu_ui(
    mut contexts: EguiContexts,
    mut menu: ResMut<DevMenu>,
    game: Option<Res<GameWorld>>,
    mode: Option<Res<State<Mode>>>,
    (mut lighting, mut models): (LightingSwitches, ModelViewer),
    mut out: MessageWriter<GameCommand>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    let menu = &mut *menu;
    let mut rects = Vec::new();
    let in_title = mode.is_some_and(|m| matches!(m.get(), Mode::Title | Mode::Editor));

    let button = dev_button(&ctx, menu);
    rects.push(button);

    let mut commands: Vec<Command> = Vec::new();
    if menu.open {
        let screen = ctx.content_rect();
        let window = egui::Window::new("Dev menu")
            .default_pos(egui::pos2(8.0, 84.0))
            .default_width(380.0f32.min(screen.width() - 16.0))
            .max_height(screen.height() - 50.0)
            .resizable(true)
            .collapsible(true)
            .show(&ctx, |ui| match game.as_deref() {
                None => {
                    ui.label("No world is loaded.");
                }
                Some(_) if in_title => {
                    ui.label("Start the game to use the dev menu.");
                }
                Some(game) => {
                    let body = (screen.height() - 340.0).max(160.0);
                    let view = (&mut lighting, &mut models);
                    menu_body(ui, menu, &game.0, view, body, &mut commands);
                }
            });
        if let Some(window) = window {
            rects.push(window.response.rect);
        }
    }
    menu.rects = rects;
    out.write_batch(commands.into_iter().map(GameCommand));
    Ok(())
}

fn menu_body(
    ui: &mut egui::Ui,
    menu: &mut DevMenu,
    world: &World,
    (lighting, models): (&mut LightingSwitches, &mut ModelViewer),
    body: f32,
    out: &mut Vec<Command>,
) {
    ui.horizontal_wrapped(|ui| {
        for tab in Tab::ALL {
            ui.selectable_value(&mut menu.tab, tab, tab.name());
        }
    });
    ui.separator();
    egui::ScrollArea::vertical()
        .id_salt("dev_body")
        .max_height(body)
        .show(ui, |ui| match menu.tab {
            Tab::State => state_tab(ui, world),
            Tab::Time => time_tab(ui, menu, world, out),
            Tab::Travel => travel_tab(ui, menu, world, out),
            Tab::People => people_tab(ui, menu, world, out),
            Tab::Items => items_tab(ui, menu, world, out),
            Tab::World => {
                lighting_switches(ui, lighting);
                model_viewer(ui, models);
                world_tab(ui, menu, world, out);
            }
            Tab::Quests => quests_tab(ui, world, out),
            Tab::Combat => combat_tab(ui, menu, world, out),
        });
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Log");
        if ui.small_button("Clear").clicked() {
            menu.log.clear();
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("dev_log")
        .max_height(90.0)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            for line in &menu.log {
                let colour = if line.starts_with('!') {
                    egui::Color32::LIGHT_RED
                } else {
                    ui.visuals().text_color()
                };
                ui.label(egui::RichText::new(line).small().color(colour));
            }
        });
}

fn debug(out: &mut Vec<Command>, command: DebugCommand) {
    out.push(Command::Debug(command));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tab holds the view on a foe in a fight. egui gives its focus to the
    /// first thing that will have it on Tab, and whatever has it takes every
    /// key from the game: the player could not walk any more.
    #[test]
    fn tab_does_not_take_the_keys_from_the_game() {
        let ctx = egui::Context::default();
        let mut menu = DevMenu::default();
        let press = |pressed| egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [vec![], vec![press(true)], vec![press(false)], vec![]] {
            ctx.begin_pass(egui::RawInput {
                events,
                ..default()
            });
            dev_button(&ctx, &mut menu);
            ctx.end_pass().drop_without_applying_deltas();
            assert!(!ctx.egui_wants_keyboard_input());
        }
    }
}
