//! DEBUG: the dev menu's time tab.

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::calendar::{DAYS_PER_MONTH, MONTHS};
use varif_core::{Command, Date, DebugCommand, TimeMode, World};

use super::{debug, DevMenu};

pub(super) fn time_tab(
    ui: &mut egui::Ui,
    menu: &mut DevMenu,
    world: &World,
    out: &mut Vec<Command>,
) {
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
