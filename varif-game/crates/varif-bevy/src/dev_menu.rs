//! DEBUG: the dev menu, an egui window over the game for testing by hand.
//!
//! F1 or the backquote key opens and closes it, and so does the small
//! **DEV** button in the top-right corner (for the phone). Everything it
//! changes goes to the world as a [`Command`], most of them
//! [`Command::Debug`] ([`DebugCommand`]), through the one command stage, so
//! a run that used the menu still replays exactly.
//!
//! Built with the `dev-menu` feature, which is on by default and in the web
//! build. `cargo bevy --no-default-features --features editor` leaves it out.

use std::sync::OnceLock;

use bevy::prelude::*;
use bevy_egui::{
    egui, input::EguiWantsInput, EguiContexts, EguiGlobalSettings, EguiPlugin,
    EguiPrimaryContextPass, PrimaryEguiContext,
};
use varif_core::calendar::{DAYS_PER_MONTH, MONTHS};
use varif_core::combat::Severity;
use varif_core::knowledge::{Knowledge, MapCell};
use varif_core::mob::{mobs, MobId};
use varif_core::space::{MAP_HEIGHT, MAP_WIDTH};
use varif_core::{
    Climates, Command, CrossingState, Date, DebugCommand, Event, FactionId, Item, ItemType,
    PersonId, PlaceId, SiteId, SkyState, Stat, TimeMode, TravelMode, World,
};

use crate::game::{CommandRefused, CoreEvent, GameCommand, GameSet, GameWorld, Mode};
use crate::input::PointerShields;
use crate::render::camera::ScreenCamera;

/// The climates the weather is drawn from, for the state tab.
const WEATHER_RON: &str = include_str!("../../../data/world/weather.ron");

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
    goods_name: String,
    goods_count: u32,
    // World.
    new_flag: String,
    // Combat.
    mob: Option<MobId>,
    mob_count: u8,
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
            goods_name: String::new(),
            goods_count: 1,
            new_flag: String::new(),
            mob: None,
            mob_count: 1,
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

fn dev_menu_ui(
    mut contexts: EguiContexts,
    mut menu: ResMut<DevMenu>,
    game: Option<Res<GameWorld>>,
    mode: Option<Res<State<Mode>>>,
    mut out: MessageWriter<GameCommand>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    let menu = &mut *menu;
    let mut rects = Vec::new();
    let in_title = mode.is_some_and(|m| matches!(m.get(), Mode::Title | Mode::Editor));

    let button = egui::Area::new(egui::Id::new("dev_toggle"))
        // Under the compass (or the strategy map's Parchment button) and the
        // F3 readout, which share the top right corner.
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-6.0, 84.0))
        .show(&ctx, |ui| {
            let label = if menu.open { "DEV x" } else { "DEV" };
            let button = egui::Button::new(label).wrap_mode(egui::TextWrapMode::Extend);
            if ui.add(button).clicked() {
                menu.open = !menu.open;
            }
        });
    rects.push(button.response.rect);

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
                    menu_body(ui, menu, &game.0, body, &mut commands);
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
            Tab::World => world_tab(ui, menu, world, out),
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

// ---------------------------------------------------------------- State

fn state_tab(ui: &mut egui::Ui, world: &World) {
    let grid = |ui: &mut egui::Ui, rows: Vec<(&str, String)>| {
        egui::Grid::new(ui.next_auto_id())
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                for (key, value) in rows {
                    ui.label(key);
                    ui.label(value);
                    ui.end_row();
                }
            });
    };
    let place = world.place(world.party_at);
    let site = place
        .zip(world.party_site)
        .and_then(|(p, s)| p.site(s))
        .map_or("-".to_string(), |s| s.name.clone());
    let journey = world.journey.map_or("-".to_string(), |j| {
        format!(
            "{} to {}, {:?} of {:?}",
            world.place_name(j.from),
            world.place_name(j.to),
            j.walked,
            j.length
        )
    });
    static CLIMATES: OnceLock<Option<Climates>> = OnceLock::new();
    let weather = CLIMATES
        .get_or_init(|| Climates::parse(WEATHER_RON).ok())
        .as_ref()
        .and_then(|c| world.party_weather(c))
        .map_or("-".to_string(), |w| {
            format!(
                "{:?}, wind {} from {}°, {:?}{}",
                w.sky,
                w.wind_force,
                w.wind_from_deg,
                w.visibility,
                if world.weather_override.is_some() {
                    " (pinned)"
                } else {
                    ""
                }
            )
        });
    grid(
        ui,
        vec![
            ("Date", world.date.to_string()),
            (
                "Time",
                format!("{:02}:{:02}:{:02}", world.hour, world.minute, world.second),
            ),
            (
                "Clock",
                format!(
                    "{:?}, ×{}{}",
                    world.time_mode,
                    world.time_scale,
                    if world.clock_paused { ", paused" } else { "" }
                ),
            ),
            ("Daylight", world.is_daylight().to_string()),
            ("Weather", weather),
            (
                "Place",
                format!(
                    "{} ({})",
                    world.place_name(world.party_at),
                    world.region_name_of(world.party_at).unwrap_or("no region")
                ),
            ),
            ("Site", site),
            ("Cell", format!("{:?}", world.party_cell())),
            ("Journey", journey),
            (
                "Off road",
                world
                    .off_road
                    .map_or("-".to_string(), |o| format!("cell {:?}", o.cell)),
            ),
            ("Camped", world.camped.to_string()),
            ("Travel mode", format!("{:?}", world.travel_mode)),
            (
                "Talking to",
                world
                    .conversation
                    .and_then(|id| world.person(id))
                    .map_or("-".to_string(), |p| p.name.clone()),
            ),
            (
                "Fight",
                world.fight.as_ref().map_or("-".to_string(), |f| {
                    format!("#{}, {:?}", f.fight.id, f.cause)
                }),
            ),
            ("Flags", world.flags.len().to_string()),
            (
                "Open crimes",
                world
                    .crimes
                    .iter()
                    .filter(|c| c.status == varif_core::CrimeStatus::Open)
                    .count()
                    .to_string(),
            ),
            ("Seed", world.game_seed().to_string()),
        ],
    );
    ui.separator();
    ui.strong("Party");
    for person in world.people.iter().filter(|p| p.in_party) {
        let Some(sheet) = &person.sheet else {
            continue;
        };
        ui.label(format!(
            "{}: health {}/{}, fatigue {}, resilience {}/{}, wounds {}",
            person.name,
            sheet.health,
            sheet.max_health(),
            sheet.fatigue,
            sheet.resilience,
            sheet.max_resilience(),
            sheet.wounds.len()
        ));
    }
}

// ----------------------------------------------------------------- Time

fn time_tab(ui: &mut egui::Ui, menu: &mut DevMenu, world: &World, out: &mut Vec<Command>) {
    ui.label(format!(
        "Now: {} {:02}:{:02}",
        world.date, world.hour, world.minute
    ));
    ui.horizontal_wrapped(|ui| {
        ui.label("Run on:");
        for (label, minutes) in [
            ("+10 min", 10),
            ("+1 h", 60),
            ("+6 h", 360),
            ("+1 day", 1440),
            ("+7 days", 7 * 1440),
            ("+30 days", 30 * 1440),
        ] {
            if ui.button(label).clicked() {
                debug(out, DebugCommand::AdvanceMinutes { minutes });
            }
        }
    });
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut menu.advance_hours).range(1..=24 * 400));
        if ui.button("hours").clicked() {
            debug(
                out,
                DebugCommand::AdvanceMinutes {
                    minutes: menu.advance_hours * 60,
                },
            );
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Next:");
        for (label, hour) in [("dawn", 6), ("noon", 12), ("dusk", 19), ("midnight", 0)] {
            if ui.button(label).clicked() {
                let date = if hour > world.hour {
                    world.date
                } else {
                    world.date.next_day()
                };
                debug(
                    out,
                    DebugCommand::SetClock {
                        date,
                        hour,
                        minute: 0,
                        simulate: true,
                    },
                );
            }
        }
    });
    ui.separator();
    ui.strong("Set the clock");
    if !menu.year_set {
        menu.year = world.date.year;
        menu.year_set = true;
    }
    ui.horizontal(|ui| {
        ui.label("Year");
        ui.add(egui::DragValue::new(&mut menu.year));
        egui::ComboBox::from_id_salt("dev_month")
            .selected_text(MONTHS[(menu.month - 1) as usize])
            .show_ui(ui, |ui| {
                for (i, name) in MONTHS.iter().enumerate() {
                    ui.selectable_value(&mut menu.month, i as u32 + 1, *name);
                }
            });
        ui.label("Day");
        ui.add(egui::DragValue::new(&mut menu.day).range(1..=DAYS_PER_MONTH));
    });
    ui.horizontal(|ui| {
        ui.label("Time");
        ui.add(egui::DragValue::new(&mut menu.hour).range(0..=23));
        ui.label(":");
        ui.add(egui::DragValue::new(&mut menu.minute).range(0..=59));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Season starts:");
        for (label, month) in [("winter", 1), ("spring", 3), ("summer", 5), ("autumn", 7)] {
            if ui.small_button(label).clicked() {
                menu.month = month;
                menu.day = 1;
            }
        }
        if ui.small_button("today").clicked() {
            menu.year = world.date.year;
            menu.month = world.date.day_of_year / DAYS_PER_MONTH + 1;
            menu.day = world.date.day_of_month();
        }
    });
    ui.checkbox(
        &mut menu.simulate,
        "Simulate the time between (forward only)",
    )
    .on_hover_text(
        "On: the clock runs there, so schedules, wounds, quests and the sky move. \
         Off, or going back: the clock is set outright.",
    );
    if ui.button("Set clock").clicked() {
        if let Some(date) = Date::new(menu.year, menu.month, menu.day) {
            debug(
                out,
                DebugCommand::SetClock {
                    date,
                    hour: menu.hour,
                    minute: menu.minute,
                    simulate: menu.simulate,
                },
            );
        }
    }
    ui.separator();
    ui.strong("Clock mode");
    ui.horizontal(|ui| {
        for mode in [TimeMode::TurnBased, TimeMode::RealTime] {
            if ui
                .selectable_label(world.time_mode == mode, format!("{mode:?}"))
                .clicked()
                && world.time_mode != mode
            {
                out.push(Command::SetTimeMode { mode });
            }
        }
    });
    let mut scale = world.time_scale;
    ui.horizontal(|ui| {
        ui.label("Game minutes per real minute");
        if ui
            .add(egui::Slider::new(
                &mut scale,
                varif_core::MIN_TIME_SCALE..=varif_core::MAX_TIME_SCALE,
            ))
            .changed()
        {
            out.push(Command::SetTimeScale { scale });
        }
    });
}

// --------------------------------------------------------------- Travel

fn travel_tab(ui: &mut egui::Ui, menu: &mut DevMenu, world: &World, out: &mut Vec<Command>) {
    ui.strong("Go to a place");
    ui.horizontal(|ui| {
        ui.label("Find");
        ui.text_edit_singleline(&mut menu.place_filter);
    });
    let filter = menu.place_filter.to_lowercase();
    egui::ScrollArea::vertical()
        .id_salt("dev_places")
        .max_height(160.0)
        .show(ui, |ui| {
            for (i, place) in world.places.iter().enumerate() {
                if !filter.is_empty()
                    && !place.name.to_lowercase().contains(&filter)
                    && !place.key.contains(&filter)
                {
                    continue;
                }
                let id = PlaceId(i as u32);
                let here = if id == world.party_at { " (here)" } else { "" };
                if ui
                    .selectable_label(menu.place == Some(id), format!("{}{here}", place.name))
                    .clicked()
                {
                    menu.place = Some(id);
                    menu.site = None;
                }
            }
        });
    if let Some(place) = menu.place.and_then(|id| world.place(id)) {
        if !place.sites.is_empty() {
            egui::ComboBox::from_label("Site")
                .selected_text(
                    menu.site
                        .and_then(|s| place.site(s))
                        .map_or("its gate".to_string(), |s| s.name.clone()),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut menu.site, None, "its gate");
                    for (i, site) in place.sites.iter().enumerate() {
                        ui.selectable_value(
                            &mut menu.site,
                            Some(SiteId(i as u32)),
                            format!("{} ({:?})", site.name, site.kind),
                        );
                    }
                });
        }
        if ui.button(format!("Teleport to {}", place.name)).clicked() {
            debug(
                out,
                DebugCommand::Teleport {
                    place: menu.place.unwrap_or(world.party_at),
                    site: menu.site,
                },
            );
        }
    }
    if let Some(grid) = world.place(world.party_at).and_then(|p| p.grid.as_ref()) {
        ui.separator();
        ui.strong("Stand on a town cell");
        ui.horizontal(|ui| {
            ui.label("x");
            ui.add(
                egui::DragValue::new(&mut menu.cell.0).range(0..=grid.width().saturating_sub(1)),
            );
            ui.label("y");
            ui.add(
                egui::DragValue::new(&mut menu.cell.1).range(0..=grid.depth().saturating_sub(1)),
            );
            if ui.button("Go").clicked() {
                debug(out, DebugCommand::TeleportCell { cell: menu.cell });
            }
        });
    }
    ui.separator();
    ui.strong("Travel mode");
    ui.horizontal(|ui| {
        for mode in [TravelMode::OnFoot, TravelMode::Horse, TravelMode::Caravan] {
            if ui
                .selectable_label(world.travel_mode == mode, format!("{mode:?}"))
                .clicked()
            {
                out.push(Command::SetTravelMode { mode });
            }
        }
    });
    ui.horizontal(|ui| {
        if ui.button("Make camp").clicked() {
            out.push(Command::MakeCamp);
        }
        if ui.button("Pack up").clicked() {
            out.push(Command::PackUp);
        }
        if ui.button("Rest").clicked() {
            out.push(Command::Rest);
        }
        if ui.button("Sleep (inn)").clicked() {
            out.push(Command::Sleep);
        }
    });
    ui.separator();
    ui.strong("The map");
    if ui.button("Reveal the whole map").clicked() {
        out.push(Command::Reveal {
            knowledge: Knowledge::Area {
                from: MapCell::new(0, 0),
                to: MapCell::new(MAP_WIDTH as i32 - 1, MAP_HEIGHT as i32 - 1),
            },
        });
    }
    if ui.button("Reveal every crossing").clicked() {
        for crossing in &world.crossings {
            if !world.known.knows_crossing(&crossing.key) {
                out.push(Command::Reveal {
                    knowledge: Knowledge::Crossing(crossing.key.clone()),
                });
            }
        }
    }
}

// --------------------------------------------------------------- People

/// The person picker shared by the people and items tabs: party first,
/// then everyone with a sheet.
fn pick_person(ui: &mut egui::Ui, menu: &mut DevMenu, world: &World) {
    if menu.person.is_none() {
        menu.person = world.player_id();
    }
    ui.horizontal(|ui| {
        ui.label("Find");
        ui.text_edit_singleline(&mut menu.person_filter);
    });
    let filter = menu.person_filter.to_lowercase();
    let mut order: Vec<usize> = (0..world.people.len())
        .filter(|&i| world.people[i].sheet.is_some())
        .collect();
    order.sort_by_key(|&i| (!world.people[i].in_party, i));
    egui::ScrollArea::vertical()
        .id_salt("dev_people")
        .max_height(130.0)
        .show(ui, |ui| {
            for i in order {
                let person = &world.people[i];
                if !filter.is_empty() && !person.name.to_lowercase().contains(&filter) {
                    continue;
                }
                let id = PersonId(i as u32);
                let mut tags = Vec::new();
                if person.is_player() {
                    tags.push("player");
                } else if person.in_party {
                    tags.push("party");
                }
                if person.dead {
                    tags.push("dead");
                }
                let tags = if tags.is_empty() {
                    format!(" - {}", world.place_name(person.at))
                } else {
                    format!(" [{}]", tags.join(", "))
                };
                if ui
                    .selectable_label(
                        menu.person == Some(id),
                        format!("{} ({}){tags}", person.name, person.title),
                    )
                    .clicked()
                {
                    menu.person = Some(id);
                }
            }
        });
}

fn people_tab(ui: &mut egui::Ui, menu: &mut DevMenu, world: &World, out: &mut Vec<Command>) {
    if ui.button("Heal the whole party").clicked() {
        debug(out, DebugCommand::Heal { person: None });
    }
    ui.separator();
    pick_person(ui, menu, world);
    let Some(id) = menu.person else {
        return;
    };
    let Some(person) = world.person(id) else {
        return;
    };
    let Some(sheet) = &person.sheet else {
        return;
    };
    ui.separator();
    ui.strong(&person.name);
    ui.label(format!(
        "max health {}, vitality {}, willpower {}, fortitude {}",
        sheet.max_health(),
        sheet.vitality(),
        sheet.willpower(),
        sheet.fortitude()
    ));
    // The typed values follow the sheet until the person changes.
    let live: Vec<u32> = Stat::ALL.iter().map(|s| s.get(sheet)).collect();
    if menu.stats_of != Some(id) || menu.stats.len() != live.len() {
        menu.stats = live.clone();
        menu.stats_of = Some(id);
    }
    egui::Grid::new("dev_stats").num_columns(3).show(ui, |ui| {
        for (i, stat) in Stat::ALL.iter().enumerate() {
            ui.label(stat.name());
            ui.add(egui::DragValue::new(&mut menu.stats[i]));
            if menu.stats[i] != live[i] {
                if ui.small_button("Set").clicked() {
                    debug(
                        out,
                        DebugCommand::SetStat {
                            person: id,
                            stat: *stat,
                            value: menu.stats[i],
                        },
                    );
                }
            } else {
                ui.label("");
            }
            ui.end_row();
        }
    });
    if ui.small_button("Reset typed values").clicked() {
        menu.stats = live;
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("Heal").clicked() {
            debug(out, DebugCommand::Heal { person: Some(id) });
        }
        for severity in [Severity::Light, Severity::Serious, Severity::Grave] {
            if ui.button(format!("+{severity:?} wound")).clicked() {
                debug(
                    out,
                    DebugCommand::AddWound {
                        person: id,
                        severity,
                    },
                );
            }
        }
    });
    if !sheet.wounds.is_empty() {
        ui.label(format!(
            "Wounds: {}",
            sheet
                .wounds
                .iter()
                .map(|w| format!("{:?} ({} days)", w.severity, w.days_left))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !person.is_player() {
        ui.separator();
        if let Some(attitude) = sheet.role.attitude() {
            let mut value = attitude;
            ui.horizontal(|ui| {
                ui.label("Attitude to the player");
                if ui
                    .add(egui::Slider::new(
                        &mut value,
                        varif_core::MIN_ATTITUDE..=varif_core::MAX_ATTITUDE,
                    ))
                    .drag_stopped()
                {
                    out.push(Command::SetAttitude {
                        person: id,
                        index: value,
                    });
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if person.in_party {
                if ui.button("Leave the party").clicked() {
                    debug(out, DebugCommand::LeaveParty { person: id });
                }
            } else if !person.dead && ui.button("Join the party").clicked() {
                debug(out, DebugCommand::JoinParty { person: id });
            }
            if person.dead {
                if ui.button("Revive").clicked() {
                    debug(out, DebugCommand::Revive { person: id });
                }
            } else if ui.button("Kill").clicked() {
                out.push(Command::Kill {
                    person: id,
                    by: None,
                });
            }
            if ui.button("Talk").clicked() {
                out.push(Command::Interact { person: id });
            }
            if ui.button("Attack").clicked() {
                out.push(Command::BeginFight { person: id });
            }
        });
        ui.label(
            egui::RichText::new("Talk and Attack need them nearby: Join or Teleport first.")
                .small(),
        );
    }
}

// ---------------------------------------------------------------- Items

fn items_tab(ui: &mut egui::Ui, menu: &mut DevMenu, world: &World, out: &mut Vec<Command>) {
    pick_person(ui, menu, world);
    let Some(id) = menu.person else {
        return;
    };
    let Some(sheet) = world.person(id).and_then(|p| p.sheet.as_ref()) else {
        return;
    };
    // Wear, use and take off act on the player's own gear only.
    let is_player = Some(id) == world.player_id();
    ui.separator();
    ui.strong("Pack");
    if sheet.inventory.is_empty() {
        ui.label("Empty.");
    }
    for item in &sheet.inventory {
        ui.horizontal(|ui| {
            ui.label(format!("{} × {}", item.name, item.count));
            let name = if item.item_type.is_supply() {
                item.item_type.label().to_string()
            } else {
                item.name.clone()
            };
            for (label, count) in [("-1", 1), ("-10", 10), ("all", item.count)] {
                if ui.small_button(label).clicked() {
                    debug(
                        out,
                        DebugCommand::TakeItem {
                            person: id,
                            name: name.clone(),
                            count,
                        },
                    );
                }
            }
            if item.slot.is_some() && is_player {
                if let Some(slot) = item.slot {
                    if ui.small_button("wear").clicked() {
                        out.push(Command::Equip {
                            item: item.name.clone(),
                            slot,
                        });
                    }
                }
            }
            if is_player && !item.effects.is_empty() && ui.small_button("use").clicked() {
                out.push(Command::Use {
                    item: item.name.clone(),
                });
            }
        });
    }
    if !sheet.equipped.is_empty() {
        ui.strong("Worn");
        for worn in &sheet.equipped {
            ui.horizontal(|ui| {
                ui.label(format!("{:?}: {}", worn.slot, worn.item.name));
                if is_player && ui.small_button("take off").clicked() {
                    out.push(Command::Unequip { slot: worn.slot });
                }
            });
        }
    }
    ui.separator();
    ui.strong("Give supplies");
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("dev_supply")
            .selected_text(menu.supply.label())
            .show_ui(ui, |ui| {
                for kind in ItemType::ALL.into_iter().filter(|kind| kind.is_supply()) {
                    ui.selectable_value(&mut menu.supply, kind, kind.label());
                }
            });
        ui.add(egui::DragValue::new(&mut menu.supply_count).range(1..=100_000));
        if ui.button("Give").clicked() {
            debug(
                out,
                DebugCommand::GiveItem {
                    person: id,
                    item: Item::supply(menu.supply, menu.supply_count),
                },
            );
        }
    });
    ui.strong("Give goods");
    // Every item anyone in the world holds or wears, once by name, to copy.
    let mut known: Vec<&Item> = Vec::new();
    for item in world
        .people
        .iter()
        .filter_map(|p| p.sheet.as_ref())
        .flat_map(|s| s.inventory.iter().chain(s.equipped.iter().map(|w| &w.item)))
        .filter(|item| item.item_type == ItemType::Goods)
    {
        if !known.iter().any(|held| held.name == item.name) {
            known.push(item);
        }
    }
    known.sort_by(|a, b| a.name.cmp(&b.name));
    ui.horizontal(|ui| {
        ui.text_edit_singleline(&mut menu.goods_name);
        ui.add(egui::DragValue::new(&mut menu.goods_count).range(1..=1000));
    });
    let template = known
        .iter()
        .find(|item| item.name == menu.goods_name.trim());
    ui.horizontal(|ui| {
        let label = if template.is_some() {
            "Give (copy of the known item)"
        } else {
            "Give (plain goods)"
        };
        if ui.button(label).clicked() {
            let mut item = template
                .map(|item| (*item).clone())
                .unwrap_or_else(|| Item::goods(menu.goods_name.trim(), 1));
            item.count = menu.goods_count;
            debug(out, DebugCommand::GiveItem { person: id, item });
        }
    });
    if !known.is_empty() {
        egui::CollapsingHeader::new(format!("Known items ({})", known.len()))
            .id_salt("dev_known_items")
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for item in &known {
                        if ui.small_button(&item.name).clicked() {
                            menu.goods_name = item.name.clone();
                        }
                    }
                });
            });
    }
}

// ---------------------------------------------------------------- World

fn world_tab(ui: &mut egui::Ui, menu: &mut DevMenu, world: &World, out: &mut Vec<Command>) {
    ui.strong("Weather");
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(world.weather_override.is_none(), "as drawn")
            .clicked()
        {
            debug(out, DebugCommand::SetWeather { sky: None });
        }
        for sky in SkyState::ALL {
            if ui
                .selectable_label(world.weather_override == Some(sky), format!("{sky:?}"))
                .clicked()
            {
                debug(out, DebugCommand::SetWeather { sky: Some(sky) });
            }
        }
    });
    ui.separator();
    ui.strong(format!("Flags ({})", world.flags.len()));
    ui.horizontal(|ui| {
        ui.text_edit_singleline(&mut menu.new_flag);
        if ui.button("Set").clicked() && !menu.new_flag.trim().is_empty() {
            debug(
                out,
                DebugCommand::SetFlag {
                    flag: menu.new_flag.trim().to_string(),
                    on: true,
                },
            );
            menu.new_flag.clear();
        }
    });
    ui.horizontal_wrapped(|ui| {
        for flag in &world.flags {
            if ui.small_button(format!("{flag} x")).clicked() {
                debug(
                    out,
                    DebugCommand::SetFlag {
                        flag: flag.clone(),
                        on: false,
                    },
                );
            }
        }
    });
    ui.separator();
    ui.strong("Factions toward the player (100 is friendliest)");
    for faction in world.factions.iter().filter(|f| f.id != FactionId::PLAYER) {
        let mut value = world.hostility.get(&faction.id, &FactionId::PLAYER);
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Slider::new(
                        &mut value,
                        varif_core::MIN_HOSTILITY..=varif_core::MAX_HOSTILITY,
                    )
                    .text(&faction.name),
                )
                .drag_stopped()
            {
                out.push(Command::SetHostility {
                    from: faction.id.clone(),
                    toward: FactionId::PLAYER,
                    index: value,
                });
            }
        });
    }
    ui.separator();
    let open = world
        .crimes
        .iter()
        .filter(|c| c.status == varif_core::CrimeStatus::Open)
        .count();
    ui.horizontal(|ui| {
        ui.strong(format!(
            "Crimes: {} recorded, {open} open",
            world.crimes.len()
        ));
        if open > 0 && ui.button("Pardon all").clicked() {
            debug(out, DebugCommand::PardonAllCrimes);
        }
    });
    if !world.crossings.is_empty() {
        ui.separator();
        egui::CollapsingHeader::new(format!("Crossings ({})", world.crossings.len()))
            .id_salt("dev_crossings")
            .show(ui, |ui| {
                for crossing in &world.crossings {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} ({:?})", crossing.name, crossing.state));
                        for state in [
                            CrossingState::Intact,
                            CrossingState::Damaged,
                            CrossingState::Destroyed,
                            CrossingState::Closed,
                        ] {
                            if crossing.state != state
                                && ui.small_button(format!("{state:?}")).clicked()
                            {
                                out.push(Command::SetCrossingState {
                                    crossing: crossing.key.clone(),
                                    state,
                                });
                            }
                        }
                    });
                }
            });
    }
}

// --------------------------------------------------------------- Quests

fn quests_tab(ui: &mut egui::Ui, world: &World, out: &mut Vec<Command>) {
    if world.quests.is_empty() {
        ui.label("This world has no quests.");
    }
    for quest in &world.quests {
        let state = world.quest_state(&quest.key);
        let status = match state {
            None => "not started".to_string(),
            Some(s) if s.is_over() => format!("over, at {}", s.stage),
            Some(s) => format!("at {}", s.stage),
        };
        egui::CollapsingHeader::new(format!("{} - {status}", quest.name))
            .id_salt(("dev_quest", &quest.key))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if state.is_none() && ui.button("Start").clicked() {
                        out.push(Command::StartQuest {
                            quest: quest.key.clone(),
                        });
                    }
                    if state.is_some_and(|s| !s.is_over()) && ui.button("Abandon").clicked() {
                        out.push(Command::AbandonQuest {
                            quest: quest.key.clone(),
                        });
                    }
                });
                ui.label("Jump to stage:");
                ui.horizontal_wrapped(|ui| {
                    for stage in &quest.stages {
                        let here = state.is_some_and(|s| s.stage == stage.key);
                        if ui.selectable_label(here, &stage.key).clicked() {
                            out.push(Command::SetQuestStage {
                                quest: quest.key.clone(),
                                stage: stage.key.clone(),
                            });
                        }
                    }
                });
            });
    }
}

// --------------------------------------------------------------- Combat

fn combat_tab(ui: &mut egui::Ui, menu: &mut DevMenu, world: &World, out: &mut Vec<Command>) {
    if let Some(active) = &world.fight {
        ui.label(format!(
            "In fight #{} ({:?}), round {}",
            active.fight.id, active.cause, active.fight.round
        ));
        ui.horizontal(|ui| {
            if ui.button("Auto-resolve").clicked() {
                out.push(Command::AutoResolve);
            }
            if ui.button("End the fight now").clicked() {
                debug(out, DebugCommand::AbortFight);
            }
        });
        ui.separator();
    }
    ui.strong("Encounters");
    if ui
        .button("Force a road encounter (what the road would draw)")
        .clicked()
    {
        debug(out, DebugCommand::ForceEncounter { mob: None });
    }
    let chosen = menu
        .mob
        .as_ref()
        .and_then(|id| mobs().get(id))
        .map_or("pick a beast".to_string(), |def| def.name.clone());
    egui::ComboBox::from_id_salt("dev_mob")
        .selected_text(chosen)
        .show_ui(ui, |ui| {
            for (id, def) in mobs() {
                ui.selectable_value(
                    &mut menu.mob,
                    Some(id.clone()),
                    format!(
                        "{} ({}{})",
                        def.name,
                        if def.hostile { "hostile" } else { "wary" },
                        if def.huntable() { ", huntable" } else { "" }
                    ),
                );
            }
        });
    if let Some(def) = menu.mob.as_ref().and_then(|id| mobs().get(id)) {
        let (fewest, most) = def.group;
        ui.horizontal(|ui| {
            ui.label("How many");
            ui.add(egui::DragValue::new(&mut menu.mob_count).range(fewest.max(1)..=most.max(1)));
        });
        ui.horizontal_wrapped(|ui| {
            if def.meetable() && ui.button("Meet them").clicked() {
                out.push(Command::MeetMobs {
                    mob: def.id.clone(),
                    count: menu.mob_count,
                });
            }
            if ui.button("Encounter").clicked() {
                debug(
                    out,
                    DebugCommand::ForceEncounter {
                        mob: Some(def.id.clone()),
                    },
                );
            }
            if def.huntable() && ui.button("Hunt").clicked() {
                out.push(Command::Hunt {
                    mob: def.id.clone(),
                    count: None,
                });
            }
        });
    }
    ui.separator();
    ui.strong("People nearby");
    let nearby = world.nearby_npcs();
    if nearby.is_empty() {
        ui.label("Nobody. Teleport someone in from the People tab.");
    }
    for id in nearby {
        let Some(person) = world.person(id) else {
            continue;
        };
        ui.horizontal(|ui| {
            ui.label(&person.name);
            if ui.small_button("Talk").clicked() {
                out.push(Command::Interact { person: id });
            }
            if ui.small_button("Attack").clicked() {
                out.push(Command::BeginFight { person: id });
            }
        });
    }
    if !world.haunts.is_empty() {
        ui.separator();
        ui.strong("Haunts");
        for haunt in &world.haunts {
            ui.horizontal(|ui| {
                ui.label(format!("{haunt:?}"));
                if ui.small_button("Lift").clicked() {
                    out.push(Command::LiftHaunt {
                        spirit: haunt.spirit,
                    });
                }
            });
        }
    }
}
