//! World mode's Town view: the selected place's town grid, painted a layer
//! at a time. The grid is drawn top-down, as the rules see it: a square a
//! cell, shaded by height, blocked cells crossed out, ramps hatched, open
//! cells no gate reaches outlined in red, and each site a labelled dot.
//!
//! Click or drag to paint with the layer's brush. One stroke is one undo
//! step. The logic is in [`super::town_paint`].

use bevy_egui::egui;
use varif_core::{Place, StampMode, TownGrid, MAX_TOWN_HEIGHT};

use super::town_paint::{paint, resize, unreached, Brush};
use super::world_mode::WorldMode;

/// The layer the painter's brush sets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layer {
    #[default]
    Height,
    Walkable,
    Ramp,
    Sites,
}

/// The Town view's own state: the layer, each layer's brush, and where the
/// grid was drawn.
#[derive(Clone, Debug)]
pub struct TownPainter {
    pub layer: Layer,
    /// The height brush, 0 to 7.
    pub height: u8,
    /// The walkable brush: open, or blocked.
    pub open: bool,
    /// The ramp brush: a ramp, or none.
    pub ramp: bool,
    /// The site the Sites brush moves.
    pub site: Option<String>,
    /// The size typed for a resize, before it is applied.
    pub size: Option<TypedSize>,
    /// Where the grid was drawn last frame, and a cell's side there.
    pub rect: Option<(egui::Rect, f32)>,
    /// The cell the stroke last painted, to fill in the cells a fast drag
    /// skips.
    last: Option<(u32, u32)>,
}

/// A size typed into the resize boxes, and the grid it was typed for: the
/// place and the grid's size then. It counts only while both still hold, so
/// it does not follow the painter to another place or survive an undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedSize {
    pub place: String,
    pub was: (u32, u32),
    pub typed: (u32, u32),
}

impl TownPainter {
    /// The size the resize boxes show for `place`'s grid, now `current`.
    pub fn size_for(&self, place: &str, current: (u32, u32)) -> (u32, u32) {
        match &self.size {
            Some(typed) if typed.place == place && typed.was == current => typed.typed,
            _ => current,
        }
    }
}

impl Default for TownPainter {
    fn default() -> Self {
        TownPainter {
            layer: Layer::Height,
            height: 1,
            open: false,
            ramp: true,
            site: None,
            size: None,
            rect: None,
            last: None,
        }
    }
}

impl TownPainter {
    /// The brush of the layer in use, for `place`.
    pub fn brush(&self, place: &Place) -> Option<Brush> {
        match self.layer {
            Layer::Height => Some(Brush::Height(self.height)),
            Layer::Walkable => Some(Brush::Walkable(self.open)),
            Layer::Ramp => Some(Brush::Ramp(self.ramp)),
            Layer::Sites => self
                .site
                .clone()
                .filter(|key| place.sites.iter().any(|site| site.key == *key))
                .or_else(|| place.sites.first().map(|site| site.key.clone()))
                .map(Brush::Site),
        }
    }
}

/// The cell under `pointer` in a grid drawn in `rect` with cells `side`
/// across, or `None` off it.
pub fn cell_at(rect: egui::Rect, side: f32, pointer: egui::Pos2) -> Option<(u32, u32)> {
    if !rect.contains(pointer) {
        return None;
    }
    let at = (pointer - rect.min) / side;
    Some((at.x as u32, at.y as u32))
}

/// The cells on the line from `a` to `b`, both ends included, a step at a
/// time, so a fast drag paints every cell it crosses.
pub fn cells_between(a: (u32, u32), b: (u32, u32)) -> Vec<(u32, u32)> {
    let (dx, dy) = (b.0 as i64 - a.0 as i64, b.1 as i64 - a.1 as i64);
    let steps = dx.abs().max(dy.abs());
    if steps == 0 {
        return vec![a];
    }
    (0..=steps)
        .map(|step| {
            let x = a.0 as f64 + dx as f64 * step as f64 / steps as f64;
            let y = a.1 as f64 + dy as f64 * step as f64 / steps as f64;
            (x.round() as u32, y.round() as u32)
        })
        .collect()
}

const LOW: egui::Color32 = egui::Color32::from_rgb(70, 112, 64);
const HIGH: egui::Color32 = egui::Color32::from_rgb(214, 196, 140);
const BLOCKED: egui::Color32 = egui::Color32::from_rgb(40, 34, 32);
const CUT_OFF: egui::Color32 = egui::Color32::from_rgb(230, 60, 50);
const GATE: egui::Color32 = egui::Color32::from_rgb(220, 70, 60);
const SITE: egui::Color32 = egui::Color32::from_rgb(250, 235, 190);

fn height_colour(height: u8) -> egui::Color32 {
    let t = f32::from(height) / f32::from(MAX_TOWN_HEIGHT);
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t) as u8;
    egui::Color32::from_rgb(
        mix(LOW.r(), HIGH.r()),
        mix(LOW.g(), HIGH.g()),
        mix(LOW.b(), HIGH.b()),
    )
}

/// The Town view for the selected place.
pub fn town_view(ui: &mut egui::Ui, world: &mut WorldMode, status: &mut String) {
    let Some(at) = world.place else {
        ui.label("Pick a place in the Places list to paint its town grid.");
        return;
    };
    let place = world.doc.world().places[at].clone();
    ui.heading(format!("{}: town grid", place.name));
    let Some(town) = world.doc.town_of(&place.key) else {
        if place.sites.is_empty() {
            ui.weak("This place has no sites, so there is nowhere to walk to. Add its gate first.");
        } else if ui.button("Make a town grid").clicked() {
            *status = match world.doc.new_town(at) {
                Ok(_) => format!("Made a town grid for {}. It is not saved yet.", place.key),
                Err(message) => message,
            };
        }
        return;
    };
    let grid = world.doc.world().towns[town].clone();

    // ---- How the grid sits on the ground (step 69) ----
    ui.horizontal(|ui| {
        ui.label("Sits on the ground");
        let mut stamp = grid.stamp;
        ui.radio_value(&mut stamp, StampMode::Terraced, "Terraced")
            .on_hover_text("A flat base, graded back to the ground round it");
        ui.radio_value(&mut stamp, StampMode::Draped, "Draped")
            .on_hover_text("Each height stands on the ground under it");
        if stamp != grid.stamp {
            let mut after = grid.clone();
            after.stamp = stamp;
            *status = match world.doc.set_town(town, after) {
                Ok(()) => format!("{} is now {stamp:?}. It is not saved yet.", place.name),
                Err(message) => message,
            };
        }
        ui.toggle_value(&mut world.preview.open, "3D preview");
    });
    let grid = world.doc.world().towns[town].clone();

    // ---- The brush ----
    let painter = &mut world.painter;
    ui.horizontal(|ui| {
        for (layer, label) in [
            (Layer::Height, "Height"),
            (Layer::Walkable, "Walkable"),
            (Layer::Ramp, "Ramp"),
            (Layer::Sites, "Sites"),
        ] {
            if ui.selectable_label(painter.layer == layer, label).clicked() {
                painter.layer = layer;
            }
        }
        ui.separator();
        match painter.layer {
            Layer::Height => {
                ui.add(egui::Slider::new(&mut painter.height, 0..=MAX_TOWN_HEIGHT).text("steps"));
            }
            Layer::Walkable => {
                ui.radio_value(&mut painter.open, true, "Open");
                ui.radio_value(&mut painter.open, false, "Blocked");
            }
            Layer::Ramp => {
                ui.radio_value(&mut painter.ramp, true, "Ramp");
                ui.radio_value(&mut painter.ramp, false, "No ramp");
            }
            Layer::Sites => {
                let shown = painter
                    .brush(&place)
                    .and_then(|brush| match brush {
                        Brush::Site(key) => Some(key),
                        _ => None,
                    })
                    .unwrap_or_default();
                egui::ComboBox::from_id_salt("town_site")
                    .selected_text(&shown)
                    .show_ui(ui, |ui| {
                        for site in &place.sites {
                            let label = format!("{} ({})", site.name, site.key);
                            ui.selectable_value(&mut painter.site, Some(site.key.clone()), label);
                        }
                    });
                ui.weak("Click the cell it stands on.");
            }
        }
    });

    // ---- Size, delete, notes ----
    let mut changed: Option<TownGrid> = None;
    let mut delete = false;
    ui.horizontal(|ui| {
        let current = (grid.width(), grid.depth());
        let (mut width, mut depth) = painter.size_for(&place.key, current);
        ui.label("Size");
        let wide = ui.add(egui::DragValue::new(&mut width).range(1..=256));
        ui.label("×");
        let deep = ui.add(egui::DragValue::new(&mut depth).range(1..=256));
        if wide.changed() || deep.changed() {
            painter.size = Some(TypedSize {
                place: place.key.clone(),
                was: current,
                typed: (width, depth),
            });
        }
        let differs = (width, depth) != (grid.width(), grid.depth());
        if ui
            .add_enabled(differs, egui::Button::new("Resize"))
            .clicked()
        {
            match resize(&grid, width, depth) {
                Ok(after) => {
                    changed = Some(after);
                    painter.size = None;
                }
                Err(message) => *status = message,
            }
        }
        ui.separator();
        if ui.button("Delete grid").clicked() {
            delete = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label("Notes");
        let mut notes = grid.notes.clone();
        let response = ui.add(
            egui::TextEdit::multiline(&mut notes)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        if response.gained_focus() {
            world.doc.begin_typing();
        }
        if response.changed() {
            let mut after = grid.clone();
            after.notes = notes;
            changed = Some(after);
        }
        if response.lost_focus() {
            world.doc.end_typing();
        }
    });
    if delete {
        painter.size = None;
        *status = match world.doc.delete_town(town) {
            Ok(()) => format!(
                "Deleted the town grid of {}. It is not saved yet.",
                place.key
            ),
            Err(message) => message,
        };
        return;
    }
    if let Some(after) = changed {
        if let Err(message) = world.doc.set_town(town, after) {
            *status = message;
        }
        return;
    }

    // ---- The grid ----
    let (width, depth) = (grid.width().max(1), grid.depth().max(1));
    let room = ui.available_size() - egui::vec2(0.0, 24.0);
    let side = (room.x / width as f32)
        .min(room.y / depth as f32)
        .floor()
        .clamp(6.0, 40.0);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(side * width as f32, side * depth as f32),
        egui::Sense::click_and_drag(),
    );
    world.painter.rect = Some((rect, side));
    draw_grid(ui, rect, side, &grid, &place, world.painter.layer);

    // ---- The pointer ----
    let brush = world.painter.brush(&place);
    let mut cells: Vec<(u32, u32)> = Vec::new();
    if response.drag_started() {
        world.doc.begin_typing();
        world.painter.last = ui
            .input(|input| input.pointer.press_origin())
            .and_then(|origin| cell_at(rect, side, origin));
        cells.extend(world.painter.last);
    }
    if response.dragged() {
        if let Some(now) = response
            .interact_pointer_pos()
            .and_then(|pointer| cell_at(rect, side, pointer))
        {
            match world.painter.last {
                Some(last) => cells.extend(cells_between(last, now)),
                None => cells.push(now),
            }
            world.painter.last = Some(now);
        }
    }
    if response.clicked() {
        cells.extend(
            response
                .interact_pointer_pos()
                .and_then(|pointer| cell_at(rect, side, pointer)),
        );
    }
    if let Some(brush) = brush {
        let mut painted = world.doc.world().towns[town].clone();
        let mut any = false;
        for cell in cells {
            if let Some(after) = paint(&painted, cell, &brush) {
                painted = after;
                any = true;
            }
        }
        if any {
            if let Err(message) = world.doc.set_town(town, painted) {
                *status = message;
            }
        }
    }
    if response.drag_stopped() {
        world.doc.end_typing();
        world.painter.last = None;
    }

    // ---- What is under the pointer ----
    let grid = &world.doc.world().towns[town];
    let under = response
        .hover_pos()
        .and_then(|pointer| cell_at(rect, side, pointer))
        .filter(|&(x, y)| x < grid.width() && y < grid.depth());
    ui.label(match under {
        Some((x, y)) => {
            let site = grid
                .sites
                .iter()
                .find(|(_, &cell)| cell == (x, y))
                .map(|(key, _)| format!(", site {key}"))
                .unwrap_or_default();
            format!(
                "Cell ({x}, {y}): height {}, {}{}{site}",
                grid.height_at(x, y).unwrap_or(0),
                if grid.walkable(x, y) {
                    "open"
                } else {
                    "blocked"
                },
                if grid.ramp(x, y) { ", ramp" } else { "" },
            )
        }
        None => "Click or drag on the grid to paint.".to_string(),
    });
}

/// Draws the grid's cells and sites.
fn draw_grid(
    ui: &egui::Ui,
    rect: egui::Rect,
    side: f32,
    grid: &TownGrid,
    place: &Place,
    layer: Layer,
) {
    let painter = ui.painter_at(rect);
    let cut_off = unreached(grid, place);
    let font = egui::FontId::monospace((side * 0.55).min(14.0));
    // Only what is in sight: a true-scale town has hundreds of thousands.
    let shown = ui.clip_rect().intersect(rect);
    let cells = |from: f32, to: f32, start: f32, count: u32| {
        let first = ((from - start) / side).floor().max(0.0) as u32;
        let last = ((to - start) / side).ceil().max(0.0) as u32;
        first..last.min(count)
    };
    for y in cells(shown.top(), shown.bottom(), rect.top(), grid.depth()) {
        for x in cells(shown.left(), shown.right(), rect.left(), grid.width()) {
            let min = rect.min + egui::vec2(x as f32 * side, y as f32 * side);
            let cell = egui::Rect::from_min_size(min, egui::vec2(side, side));
            let height = grid.height_at(x, y).unwrap_or(0);
            let shade = height.clamp(0, i16::from(MAX_TOWN_HEIGHT)) as u8;
            painter.rect_filled(cell, 0.0, height_colour(shade));
            if !grid.walkable(x, y) {
                painter.rect_filled(cell.shrink(side * 0.1), 0.0, BLOCKED);
                let stroke = egui::Stroke::new(1.0, egui::Color32::from_gray(120));
                painter.line_segment([cell.left_top(), cell.right_bottom()], stroke);
                painter.line_segment([cell.right_top(), cell.left_bottom()], stroke);
            }
            if grid.ramp(x, y) {
                let stroke = egui::Stroke::new(1.5, egui::Color32::from_rgb(60, 40, 20));
                for step in [0.25, 0.5, 0.75] {
                    painter.line_segment(
                        [
                            cell.left_bottom() + egui::vec2(0.0, -side * step),
                            cell.left_bottom() + egui::vec2(side * step, 0.0),
                        ],
                        stroke,
                    );
                }
            }
            if cut_off[y as usize][x as usize] {
                painter.rect_stroke(
                    cell.shrink(1.0),
                    0.0,
                    egui::Stroke::new(1.5, CUT_OFF),
                    egui::StrokeKind::Inside,
                );
            }
            if layer == Layer::Height && side >= 14.0 {
                painter.text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    height.to_string(),
                    font.clone(),
                    egui::Color32::from_black_alpha(140),
                );
            }
            painter.rect_stroke(
                cell,
                0.0,
                egui::Stroke::new(0.5, egui::Color32::from_black_alpha(60)),
                egui::StrokeKind::Inside,
            );
        }
    }
    for (key, &(x, y)) in &grid.sites {
        let centre = rect.min + egui::vec2((x as f32 + 0.5) * side, (y as f32 + 0.5) * side);
        let gate = place
            .sites
            .iter()
            .any(|site| site.key == *key && site.kind == varif_core::SiteKind::Gate);
        painter.circle(
            centre,
            side * 0.3,
            if gate { GATE } else { SITE },
            egui::Stroke::new(1.0, egui::Color32::BLACK),
        );
        painter.text(
            centre + egui::vec2(side * 0.35, -side * 0.35),
            egui::Align2::LEFT_BOTTOM,
            key,
            egui::FontId::proportional(12.0),
            egui::Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_typed_size_stays_with_its_place_and_grid() {
        let painter = TownPainter {
            size: Some(TypedSize {
                place: "sthepenhall".into(),
                was: (18, 10),
                typed: (24, 12),
            }),
            ..TownPainter::default()
        };
        assert_eq!(painter.size_for("sthepenhall", (18, 10)), (24, 12));
        // Another place, or the same grid after an undo changed its size.
        assert_eq!(painter.size_for("yhlgrym", (20, 12)), (20, 12));
        assert_eq!(painter.size_for("sthepenhall", (30, 20)), (30, 20));
    }
    use super::*;
    use crate::editor::logic::{data_copy, scratch_dir, TEST_MAIN};
    use crate::editor::world_mode::{WorldAction, WorldView};
    use crate::editor::EditorState;

    #[test]
    fn a_line_of_cells_has_no_gaps() {
        assert_eq!(cells_between((2, 2), (2, 2)), vec![(2, 2)]);
        assert_eq!(
            cells_between((2, 2), (5, 2)),
            vec![(2, 2), (3, 2), (4, 2), (5, 2)]
        );
        let diagonal = cells_between((0, 0), (3, 6));
        assert_eq!(diagonal.len(), 7);
        assert!(diagonal
            .windows(2)
            .all(|pair| pair[0].0.abs_diff(pair[1].0) <= 1 && pair[0].1.abs_diff(pair[1].1) <= 1));
    }

    #[test]
    fn a_pointer_falls_in_the_cell_under_it() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 50.0));
        assert_eq!(cell_at(rect, 10.0, egui::pos2(10.0, 20.0)), Some((0, 0)));
        assert_eq!(cell_at(rect, 10.0, egui::pos2(35.0, 49.0)), Some((2, 2)));
        assert_eq!(cell_at(rect, 10.0, egui::pos2(5.0, 30.0)), None);
    }

    // ---- The view, headless, with a pointer ----

    struct Screen {
        ctx: egui::Context,
        time: f64,
    }

    impl Screen {
        fn new() -> Screen {
            Screen {
                ctx: egui::Context::default(),
                time: 0.0,
            }
        }

        fn frame(&mut self, state: &mut EditorState, events: Vec<egui::Event>) {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 800.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let EditorState { world, status, .. } = state;
            let mut output = self.ctx.run_ui(input, |ui| town_view(ui, world, status));
            output.textures_delta.clear();
        }

        fn press(&mut self, state: &mut EditorState, at: egui::Pos2, pressed: bool) {
            self.frame(
                state,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }

        fn move_to(&mut self, state: &mut EditorState, at: egui::Pos2) {
            self.frame(state, vec![egui::Event::PointerMoved(at)]);
        }

        fn click(&mut self, state: &mut EditorState, at: egui::Pos2) {
            self.move_to(state, at);
            self.press(state, at, true);
            self.press(state, at, false);
        }

        /// A drag through the middles of these cells, a frame a cell.
        fn drag(&mut self, state: &mut EditorState, cells: &[(u32, u32)]) {
            let points: Vec<egui::Pos2> = cells.iter().map(|&c| middle(state, c)).collect();
            self.move_to(state, points[0]);
            self.press(state, points[0], true);
            for &point in &points[1..] {
                self.move_to(state, point);
            }
            self.press(state, *points.last().unwrap(), false);
        }
    }

    fn middle(state: &EditorState, (x, y): (u32, u32)) -> egui::Pos2 {
        let (rect, side) = state.world.painter.rect.unwrap();
        rect.min + egui::vec2((x as f32 + 0.5) * side, (y as f32 + 0.5) * side)
    }

    fn place_index(state: &EditorState, key: &str) -> usize {
        let places = &state.world.doc.world().places;
        places.iter().position(|p| p.key == key).unwrap()
    }

    fn town(state: &EditorState, key: &str) -> TownGrid {
        let doc = &state.world.doc;
        doc.world().towns[doc.town_of(key).unwrap()].clone()
    }

    fn sthepenhall(state: &mut EditorState) -> Screen {
        state.world.place = Some(place_index(state, "sthepenhall"));
        state.world.view = WorldView::Town;
        let mut screen = Screen::new();
        screen.frame(state, Vec::new());
        screen
    }

    fn state() -> (EditorState, crate::editor::logic::ScratchDir) {
        let dir = scratch_dir();
        let state = EditorState::from_parts(TEST_MAIN.to_string(), None, dir.to_path_buf())
            .unwrap()
            .0;
        (state, dir)
    }

    /// A drag paints every cell it crosses, even one skipped between
    /// frames, in one undo step.
    #[test]
    fn a_drag_paints_every_cell_it_crosses_in_one_undo_step() {
        let (mut state, _dir) = state();
        let mut screen = sthepenhall(&mut state);
        state.world.painter.layer = Layer::Walkable;
        state.world.painter.open = false;
        let before = town(&state, "sthepenhall");
        screen.drag(&mut state, &[(2, 2), (3, 2), (4, 2)]);

        let after = town(&state, "sthepenhall");
        for x in 2..=4 {
            assert!(!after.walkable(x, 2), "cell ({x}, 2)");
        }
        assert!(after.walkable(5, 2));
        assert_eq!(after.height, before.height);

        assert_eq!(state.world.doc.undo(), Ok(true));
        assert_eq!(town(&state, "sthepenhall"), before);
        assert!(!state.world.doc.is_dirty());

        // The height brush, on a drag that skips a cell between frames:
        // the stroke still fills it.
        state.world.painter.layer = Layer::Height;
        state.world.painter.height = 3;
        screen.drag(&mut state, &[(2, 7), (4, 7)]);
        let after = town(&state, "sthepenhall");
        for x in 2..=4 {
            assert_eq!(after.height_at(x, 7), Some(3), "cell ({x}, 7)");
        }
    }

    #[test]
    fn a_click_with_the_sites_brush_moves_the_site() {
        let (mut state, _dir) = state();
        let mut screen = sthepenhall(&mut state);
        state.world.painter.layer = Layer::Sites;
        state.world.painter.site = Some("inn".to_string());
        let target = middle(&state, (10, 8));
        screen.click(&mut state, target);
        assert_eq!(town(&state, "sthepenhall").site_cell("inn"), Some((10, 8)));
        state.refresh_world_problems();
        assert!(
            state.world.problems.errors.is_empty(),
            "{:?}",
            state.world.problems
        );
    }

    #[test]
    fn drawing_the_view_changes_nothing() {
        let (mut state, _dir) = state();
        let mut screen = sthepenhall(&mut state);
        for layer in [Layer::Height, Layer::Walkable, Layer::Ramp, Layer::Sites] {
            state.world.painter.layer = layer;
            screen.frame(&mut state, Vec::new());
        }
        state.world.place = Some(place_index(&state, "atzhaim"));
        screen.frame(&mut state, Vec::new());
        assert!(!state.world.doc.is_dirty());
        assert!(!state.world.doc.history.can_undo());
    }

    /// Done when (roadmap step 24): Casimir can replace a placeholder grid
    /// himself. Sthepenhall's grid is deleted, made again, resized and
    /// painted, saved, and the game loads the painted grid.
    #[test]
    fn a_grid_made_and_painted_in_the_editor_is_the_one_the_game_walks() {
        let dir = data_copy();
        let world_dir = dir.join("world");
        let (mut state, mut context) = EditorState::load(&world_dir).unwrap();
        let at = place_index(&state, "sthepenhall");
        let old = state.world.doc.town_of("sthepenhall").unwrap();
        state.world.doc.delete_town(old).unwrap();
        let new = state.world.doc.new_town(at).unwrap();
        let grown = resize(&state.world.doc.world().towns[new], 30, 20).unwrap();
        state.world.doc.set_town(new, grown).unwrap();

        let mut screen = sthepenhall(&mut state);
        state.world.painter.layer = Layer::Height;
        state.world.painter.height = 2;
        screen.drag(&mut state, &[(20, 15), (21, 15), (22, 15)]);
        state.world.painter.layer = Layer::Walkable;
        state.world.painter.open = false;
        screen.drag(&mut state, &[(25, 0), (25, 1), (25, 2)]);
        let painted = town(&state, "sthepenhall");

        state.run_world_action(WorldAction::Save, &mut context);
        assert!(state.status.contains("towns.ron"), "{}", state.status);

        let world = crate::load_game_world(world_dir.to_str().unwrap()).unwrap();
        let place = world
            .place(world.find_place("sthepenhall").unwrap())
            .unwrap();
        let grid = place.grid.as_ref().unwrap();
        assert_eq!((grid.width(), grid.depth()), (30, 20));
        assert_eq!(grid.height_at(21, 15), Some(2));
        assert!(!grid.walkable(25, 1));
        assert_eq!(grid.height, painted.height);
        assert_eq!(grid.walkable, painted.walkable);
        assert_eq!(grid.sites, painted.sites);
    }
}
