//! The Graph tab: the quest's stages as boxes and arrows.

use super::*;

/// The branch graph: a box per stage, an arrow per way out. Drag a box to
/// move it; click one to open it in Stages.
pub(super) fn graph_tab(ui: &mut egui::Ui, quest: &mut QuestDef, mode: &mut QuestsMode) {
    ui.horizontal(|ui| {
        ui.label("Drag a stage to place it. Click one to open it.");
        if ui.button("Lay out again").clicked() {
            quest.layout.clear();
        }
    });
    let at = quest_doc::graph_positions(quest);
    let width = at.values().map(|p| p.0).fold(0.0, f32::max) + BOX_W + 40.0;
    let height = at.values().map(|p| p.1).fold(0.0, f32::max) + BOX_H + 40.0;
    let (response, painter) = ui.allocate_painter(
        egui::vec2(width.max(ui.available_width()), height.max(300.0)),
        egui::Sense::hover(),
    );
    let origin = response.rect.min + egui::vec2(20.0, 20.0);
    let rect_of = |key: &str| {
        at.get(key).map(|(x, y)| {
            egui::Rect::from_min_size(origin + egui::vec2(*x, *y), egui::vec2(BOX_W, BOX_H))
        })
    };
    let text = ui.visuals().text_color();
    let font = egui::FontId::proportional(12.0);
    let small = egui::FontId::proportional(10.0);

    for stage in &quest.stages {
        let Some(from) = rect_of(&stage.key) else {
            continue;
        };
        for (i, exit) in stage.exits.iter().enumerate() {
            let Some(to) = rect_of(&exit.to) else {
                continue;
            };
            let colour = egui::Color32::from_rgb(120, 160, 220);
            let stroke = egui::Stroke::new(1.5, colour);
            if exit.to == stage.key {
                let top = from.center_top();
                painter.circle_stroke(top + egui::vec2(0.0, -8.0), 8.0, stroke);
                continue;
            }
            let start = egui::pos2(from.right(), from.center().y + i as f32 * 6.0 - 6.0);
            let end = egui::pos2(to.left(), to.center().y);
            let (start, end) = if to.left() >= from.right() {
                (start, end)
            } else {
                (from.center_bottom(), to.center_top())
            };
            painter.arrow(start, end - start, stroke);
            let middle = start + (end - start) * 0.5;
            painter.text(
                middle + egui::vec2(0.0, -6.0),
                egui::Align2::CENTER_BOTTOM,
                format!("{}. {}", i + 1, exit.trigger.name()),
                small.clone(),
                colour,
            );
        }
    }

    let mut moved = None;
    for stage in &quest.stages {
        let Some(rect) = rect_of(&stage.key) else {
            continue;
        };
        let id = ui.id().with(("stage_box", &stage.key));
        let response = ui.interact(rect, id, egui::Sense::click_and_drag());
        let fill = match &stage.ending {
            Some(varif_core::Outcome::Succeeded) => egui::Color32::from_rgb(40, 90, 50),
            Some(varif_core::Outcome::Failed) => egui::Color32::from_rgb(110, 40, 40),
            Some(_) => egui::Color32::from_rgb(90, 80, 40),
            None => ui.visuals().extreme_bg_color,
        };
        painter.rect_filled(rect, 4.0, fill);
        let border = if mode.stage.as_deref() == Some(stage.key.as_str()) {
            egui::Stroke::new(2.0, egui::Color32::WHITE)
        } else if stage.key == quest.first {
            egui::Stroke::new(2.0, egui::Color32::from_rgb(220, 200, 100))
        } else {
            egui::Stroke::new(1.0, egui::Color32::GRAY)
        };
        painter.rect_stroke(rect, 4.0, border, egui::StrokeKind::Inside);
        painter.text(
            rect.center() + egui::vec2(0.0, -7.0),
            egui::Align2::CENTER_CENTER,
            &stage.key,
            font.clone(),
            text,
        );
        let under = match (&stage.ending, stage.objectives.len()) {
            (Some(outcome), _) => outcome.name(),
            (None, 0) => String::new(),
            (None, n) => format!("{n} objective(s)"),
        };
        painter.text(
            rect.center() + egui::vec2(0.0, 9.0),
            egui::Align2::CENTER_CENTER,
            under,
            small.clone(),
            text,
        );
        if response.dragged() {
            let (x, y) = at[&stage.key];
            let delta = response.drag_delta();
            moved = Some((stage.key.clone(), (x + delta.x, y + delta.y)));
        }
        if response.clicked() {
            mode.stage = Some(stage.key.clone());
            mode.tab = QuestTab::Stages;
        }
    }
    if let Some((key, (x, y))) = moved {
        // Keep the drawn positions of the others, so one drag does not
        // let the automatic layout move them.
        for (other, (ox, oy)) in &at {
            quest
                .layout
                .entry(other.clone())
                .or_insert((*ox as i32, *oy as i32));
        }
        quest
            .layout
            .insert(key, (x.max(0.0) as i32, y.max(0.0) as i32));
    }
}
