//! DEBUG: the dev menu's state tab.

use std::sync::OnceLock;

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::{Climates, World};

/// The climates the weather is drawn from, for the state tab.
const WEATHER_RON: &str = include_str!("../../../../data/world/weather.ron");

pub(super) fn state_tab(ui: &mut egui::Ui, world: &World) {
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
