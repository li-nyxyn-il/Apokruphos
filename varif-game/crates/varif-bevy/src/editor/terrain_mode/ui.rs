//! The terrain editor's panels: the brush, the files, the central view and the preview.

use super::*;

/// The brush, and what it paints with.
pub fn brush_controls(ui: &mut egui::Ui, mode: &mut TerrainMode) {
    let Some(Ok(session)) = &mode.session else {
        return;
    };
    ui.label("Brush");
    ui.horizontal_wrapped(|ui| {
        for (brush, label) in [
            (Brush::Raise, "Raise"),
            (Brush::Lower, "Lower"),
            (Brush::Smooth, "Smooth"),
            (Brush::Flatten, "Flatten"),
            (Brush::PaintBiome(mode.biome), "Paint biome"),
        ] {
            let on = std::mem::discriminant(&mode.brush) == std::mem::discriminant(&brush);
            if ui.selectable_label(on, label).clicked() {
                mode.brush = brush;
            }
        }
    });
    if matches!(mode.brush, Brush::PaintBiome(_)) {
        let table = &session.sculptor.maps().table;
        egui::ComboBox::from_label("Biome")
            .selected_text(table.biomes.get(mode.biome).map_or("", |b| b.name.as_str()))
            .show_ui(ui, |ui| {
                for (i, biome) in table.biomes.iter().enumerate() {
                    ui.selectable_value(&mut mode.biome, i, biome.name.as_str());
                }
            });
    }
    ui.add(egui::Slider::new(&mut mode.radius, 0..=WIDEST_BRUSH).text("Radius (cells)"));
    if !matches!(mode.brush, Brush::PaintBiome(_)) {
        ui.add(egui::Slider::new(&mut mode.strength, 1..=10).text("Metres a dab"));
    }
    ui.add(egui::Slider::new(&mut mode.hardness, 0..=256).text("Hardness"));
    ui.checkbox(&mut mode.edit_protected, "Edit the ground of roads");
}

/// Undo, Redo and Save, and the round trip to Blender. `region` is the
/// chunks Clear region works on, first and last.
pub fn file_controls(
    ui: &mut egui::Ui,
    mode: &mut TerrainMode,
    region: (ChunkCoord, ChunkCoord),
    status: &mut String,
) {
    let Some(Ok(session)) = &mut mode.session else {
        return;
    };
    ui.horizontal(|ui| {
        if ui.button("Undo").clicked() {
            session.undo();
            mode.stale = true;
            mode.preview_stale = true;
        }
        if ui.button("Redo").clicked() {
            session.redo();
            mode.stale = true;
            mode.preview_stale = true;
        }
        let save = if session.unsaved() { "Save *" } else { "Save" };
        if ui.button(save).clicked() {
            *status = session.save().unwrap_or_else(|e| e);
            mode.just_saved = true;
        }
    });
    ui.horizontal(|ui| {
        if ui
            .button("Bake")
            .on_hover_text("Writes the height map with the edits in, for Blender")
            .clicked()
        {
            *status = match session.bake() {
                Ok(path) => format!("Baked to {}.", path.display()),
                Err(e) => e,
            };
        }
        if ui
            .button("Clear region")
            .on_hover_text("Re-reads the maps and offers to clear the edits they now cover")
            .clicked()
        {
            let (lo, hi) = region;
            match session.clear_offer(lo, hi) {
                Ok(offer) => {
                    mode.offer = Some(offer);
                    mode.stale = true;
                }
                Err(e) => *status = e,
            }
        }
    });
    if let Some(offer) = &mode.offer {
        let (within, beyond) = offer.counts();
        ui.label(format!(
            "{within} edited cell(s) here are within one step of the re-read maps, {beyond} are not."
        ));
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            for (m, label) in [
                (ClearMode::WithinOneStep, "Clear within one step"),
                (ClearMode::All, "Clear all"),
                (ClearMode::Rebase, "Rebase"),
            ] {
                if ui.button(label).clicked() {
                    chosen = Some(m);
                }
            }
            if ui.button("Cancel").clicked() {
                mode.offer = None;
                mode.stale = true;
            }
        });
        if let (Some(m), Some(offer)) = (chosen, mode.offer.take()) {
            session.apply_clear(offer, m);
            mode.stale = true;
            mode.preview_stale = true;
            *status =
                "Cleared on the re-read maps; save to write the files. Undo starts again here."
                    .to_string();
        }
    }
}

/// The left panel: the brush, the overlays and the file tools.
pub fn panel(
    ui: &mut egui::Ui,
    mode: &mut TerrainMode,
    places: &[(String, ChunkCoord)],
    status: &mut String,
) {
    ui.heading("Terrain");
    let region = mode.region();
    let mut jump_to = None;
    match &mode.session {
        Some(Ok(_)) => {}
        Some(Err(message)) => {
            ui.label(message.as_str());
            return;
        }
        None => return,
    }
    brush_controls(ui, mode);
    ui.toggle_value(&mut mode.preview.open, "3D preview");
    ui.separator();
    ui.label("Show");
    ui.horizontal(|ui| {
        for (overlay, label) in [
            (Overlay::Relief, "Relief"),
            (Overlay::Walkability, "Walkability"),
            (Overlay::Edits, "Edits"),
        ] {
            if ui
                .selectable_value(&mut mode.overlay, overlay, label)
                .changed()
            {
                mode.stale = true;
            }
        }
    });
    ui.separator();
    file_controls(ui, mode, region, status);
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Jump to chunk");
        ui.add(egui::DragValue::new(&mut mode.jump.0));
        ui.add(egui::DragValue::new(&mut mode.jump.1));
        if ui.button("Go").clicked() {
            jump_to = Some(ChunkCoord::new(mode.jump.0, mode.jump.1));
        }
    });
    if !places.is_empty() {
        egui::ComboBox::from_label("Jump to place")
            .selected_text("")
            .show_ui(ui, |ui| {
                for (name, chunk) in places {
                    if ui.selectable_label(false, name.as_str()).clicked() {
                        jump_to = Some(*chunk);
                    }
                }
            });
    }
    if let Some(Ok(session)) = &mode.session {
        ui.label(format!(
            "Edited chunks: {}. Seed {}.",
            session.sculptor.edits().chunks().count(),
            session.seed
        ));
    }
    if let Some(chunk) = jump_to {
        mode.look_at(chunk);
    }
}

/// The view: the picture, and the brush or pan under the pointer.
pub fn central(ui: &mut egui::Ui, mode: &mut TerrainMode) {
    if !matches!(mode.session, Some(Ok(_))) {
        return;
    }
    let side = ui.available_width().min(ui.available_height()).max(64.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click_and_drag());
    let pointer = response.interact_pointer_pos().or(response.hover_pos());
    // Panning with the right button, a cell at a time.
    if response.dragged_by(egui::PointerButton::Secondary) {
        let cells = response.drag_delta() / side * VIEW_CELLS as f32;
        let (dx, dy) = (
            -(cells.x / CHUNK_SIZE as f32).round() as i32,
            -(cells.y / CHUNK_SIZE as f32).round() as i32,
        );
        if dx != 0 || dy != 0 {
            mode.view = ChunkCoord::new(mode.view.x + dx, mode.view.y + dy);
            mode.stale = true;
        }
    }
    let painting = response.dragged_by(egui::PointerButton::Primary)
        || response.clicked_by(egui::PointerButton::Primary);
    if painting {
        if let Some(at) = pointer {
            let cell = cell_at(
                mode.view,
                (at.x - rect.left()) / side,
                (at.y - rect.top()) / side,
            );
            if mode.last_cell != Some(cell) {
                mode.brush_dab(cell);
                mode.last_cell = Some(cell);
            }
        }
    } else {
        mode.end_stroke();
    }
    let Some(Ok(session)) = &mut mode.session else {
        return;
    };
    if mode.stale || mode.texture.is_none() {
        let image = picture(session, mode.view, mode.overlay, mode.offer.as_ref());
        match &mut mode.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::NEAREST),
            None => {
                mode.texture = Some(ui.ctx().load_texture(
                    "terrain_view",
                    image,
                    egui::TextureOptions::NEAREST,
                ));
            }
        }
        mode.stale = false;
    }
    if let Some(texture) = &mode.texture {
        let painter = ui.painter_at(rect);
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(texture.id(), rect, whole, egui::Color32::WHITE);
        if let Some(at) = response.hover_pos() {
            let r = (mode.radius as f32 + 0.5) / VIEW_CELLS as f32 * side;
            painter.circle_stroke(at, r, egui::Stroke::new(1.0, egui::Color32::WHITE));
            let cell = cell_at(
                mode.view,
                (at.x - rect.left()) / side,
                (at.y - rect.top()) / side,
            );
            let height = session.sculptor.height(cell);
            let dh = session.sculptor.edits().height_delta(cell);
            response.on_hover_text(format!(
                "cell ({}, {}), chunk ({}, {}), height {height} steps, edit {dh:+}",
                cell.x,
                cell.y,
                cell.chunk().x,
                cell.chunk().y
            ));
        }
    }
}

/// The view's picture, a pixel a cell.
pub(super) fn picture(
    session: &mut Session,
    view: ChunkCoord,
    overlay: Overlay,
    offer: Option<&ClearOffer>,
) -> egui::ColorImage {
    let mut pixels = vec![egui::Color32::BLACK; VIEW_CELLS * VIEW_CELLS];
    for cy in 0..VIEW_CHUNKS {
        for cx in 0..VIEW_CHUNKS {
            let coord = ChunkCoord::new(view.x + cx, view.y + cy);
            let edits = session.sculptor.edits().chunk(coord).cloned();
            let chunk = session.chunk(coord).clone();
            for y in 0..CHUNK_SIZE as u32 {
                for x in 0..CHUNK_SIZE as u32 {
                    let px = cx as usize * CHUNK_SIZE as usize + x as usize;
                    let py = cy as usize * CHUNK_SIZE as usize + y as usize;
                    let dh = edits.as_ref().and_then(|e| e.height_at(x as u8, y as u8));
                    let painted = edits
                        .as_ref()
                        .is_some_and(|e| e.biome_at(x as u8, y as u8).is_some());
                    pixels[py * VIEW_CELLS + px] = colour(&chunk, x, y, overlay, dh, painted);
                }
            }
        }
    }
    // The clear offer: green within one step, orange beyond.
    if let Some(offer) = offer {
        for left in &offer.leftovers {
            let dx = left.cell.x - view.origin().x;
            let dy = left.cell.y - view.origin().y;
            if (0..VIEW_CELLS as i32).contains(&dx) && (0..VIEW_CELLS as i32).contains(&dy) {
                pixels[dy as usize * VIEW_CELLS + dx as usize] = if left.steps.abs() <= 1 {
                    egui::Color32::from_rgb(80, 220, 120)
                } else {
                    egui::Color32::from_rgb(240, 150, 40)
                };
            }
        }
    }
    egui::ColorImage::new([VIEW_CELLS, VIEW_CELLS], pixels)
}

/// One cell's colour in an overlay.
pub(super) fn colour(
    chunk: &Chunk,
    x: u32,
    y: u32,
    overlay: Overlay,
    dh: Option<i16>,
    painted: bool,
) -> egui::Color32 {
    let h = i32::from(chunk.height(x, y));
    let flags = chunk.flags(x, y);
    // Relief: bands of 8 steps, lit from the north-west by the step to the
    // cell up and to the left (inside the chunk).
    let up = if x > 0 && y > 0 {
        i32::from(chunk.height(x - 1, y - 1))
    } else {
        h
    };
    let light = ((h - up) * 24).clamp(-60, 60);
    let band = if h.rem_euclid(16) < 8 { 150 } else { 135 };
    let grey = (band + light).clamp(0, 255) as u8;
    let relief = if flags & WATER != 0 {
        egui::Color32::from_rgb(40, 70, 130)
    } else if flags & STAMP != 0 {
        egui::Color32::from_rgb(grey / 2 + 60, grey / 2 + 50, grey / 2 + 40)
    } else if flags & ROAD != 0 {
        egui::Color32::from_rgb(grey / 2 + 100, grey / 2 + 80, grey / 2 + 40)
    } else {
        egui::Color32::from_rgb(grey / 2 + 30, grey / 2 + 60, grey / 2 + 30)
    };
    let dim = |c: egui::Color32| egui::Color32::from_rgb(c.r() / 2, c.g() / 2, c.b() / 2);
    match overlay {
        Overlay::Relief => relief,
        Overlay::Walkability => {
            if flags & WATER != 0 {
                egui::Color32::from_rgb(40, 70, 160)
            } else if flags & varif_core::chunk::BLOCKED != 0 {
                egui::Color32::from_rgb(20, 20, 20)
            } else if flags & CLIFF != 0 {
                egui::Color32::from_rgb(210, 50, 40)
            } else if flags & RAMP != 0 {
                egui::Color32::from_rgb(220, 200, 60)
            } else {
                dim(relief)
            }
        }
        Overlay::Edits => match dh {
            Some(d) if d > 0 => {
                egui::Color32::from_rgb((100 + 30 * i32::from(d)).min(255) as u8, 40, 40)
            }
            Some(d) => egui::Color32::from_rgb(40, 40, (100 + 30 * i32::from(-d)).min(255) as u8),
            None if painted => egui::Color32::from_rgb(60, 200, 90),
            None => dim(relief),
        },
    }
}

/// The 3D preview window: the ground at the middle of the view, as
/// sculpted.
pub fn preview_window(ctx: &egui::Context, mode: &mut TerrainMode) {
    if !mode.preview.open {
        return;
    }
    let centre = mode
        .view
        .origin()
        .offset(VIEW_CELLS as i32 / 2, VIEW_CELLS as i32 / 2);
    let mut open = true;
    egui::Window::new("Ground preview")
        .open(&mut open)
        .default_width(520.0)
        .show(ctx, |ui| {
            let Some(Ok(session)) = &mut mode.session else {
                return;
            };
            mode.preview.controls(ui);
            ui.weak("The middle of the view, as sculpted (saved or not).");
            let force = std::mem::take(&mut mode.preview_stale);
            mode.preview.show(ui, centre, force, || {
                Some(CellGrid::around(centre, |c| session.chunk(c).clone()))
            });
        });
    if !open {
        mode.preview.open = false;
    }
}
