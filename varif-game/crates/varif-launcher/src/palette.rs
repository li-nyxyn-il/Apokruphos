//! Visual styling drawn directly from Apokruphos's locked v2.5 palette
//! (`varif-art/style/palette-v2.5.json`) plus the embedded Ecumenci Golden Tree
//! icon (`varif-art/app-icon/png/apokruphos_256.png`).

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

/// Embedded Ecumenci Golden Tree PNG for the window icon and hub header.
pub const ICON_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../varif-art/app-icon/png/apokruphos_256.png"
));

// Core swatches from varif-art/style/palette-v2.5.json.
pub const VOID_INK: Color32 = Color32::from_rgb(0x07, 0x08, 0x0E);
pub const WARM_BLACK: Color32 = Color32::from_rgb(0x0D, 0x0A, 0x0B);
pub const LACE_BLACK: Color32 = Color32::from_rgb(0x17, 0x17, 0x18);
pub const CHARCOAL: Color32 = Color32::from_rgb(0x1D, 0x1C, 0x1D);
pub const BRONZE_DARK: Color32 = Color32::from_rgb(0x3F, 0x25, 0x17);
pub const ANTIQUE_BRONZE: Color32 = Color32::from_rgb(0x64, 0x43, 0x29);
pub const ORNAMENT_GOLD: Color32 = Color32::from_rgb(0xBA, 0x99, 0x74);
pub const STAR_GOLD: Color32 = Color32::from_rgb(0xD6, 0xAA, 0x5C);
pub const HIGHLIGHT_GOLD: Color32 = Color32::from_rgb(0xEF, 0xD7, 0xA5);
pub const HEARTH_DARK: Color32 = Color32::from_rgb(0x29, 0x11, 0x08);
pub const CLOAK_MID: Color32 = Color32::from_rgb(0xA1, 0x3E, 0x18);
pub const CLOAK_BRIGHT: Color32 = Color32::from_rgb(0xCC, 0x1D, 0x19);
pub const CLIFF_TEAL: Color32 = Color32::from_rgb(0x1D, 0x27, 0x29);
pub const BLUE_SHADE: Color32 = Color32::from_rgb(0x3A, 0x55, 0x60);
pub const BLUE_MID: Color32 = Color32::from_rgb(0x5B, 0x8F, 0xA8);
pub const SILVER_MID: Color32 = Color32::from_rgb(0x46, 0x56, 0x5E);
pub const PALE_SILVER: Color32 = Color32::from_rgb(0xBD, 0xCE, 0xCC);
pub const IVORY: Color32 = Color32::from_rgb(0xEB, 0xEA, 0xDC);
pub const VALLEY_GREEN: Color32 = Color32::from_rgb(0x6D, 0x7A, 0x65);

/// Decodes the embedded Golden Tree PNG into RGBA bytes and dimensions.
pub fn decode_icon() -> Result<(Vec<u8>, u32, u32), String> {
    let image = image::load_from_memory(ICON_PNG)
        .map_err(|e| format!("Could not decode embedded icon PNG: {e}"))?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Ok((image.into_raw(), width, height))
}

/// Builds an `egui::IconData` for the desktop window / taskbar icon.
pub fn window_icon() -> Option<egui::IconData> {
    let (rgba, width, height) = decode_icon().ok()?;
    Some(egui::IconData {
        rgba,
        width,
        height,
    })
}

/// Applies the dark ink-and-gold Apokruphos theme to `ctx`.
pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = VOID_INK;
    visuals.window_fill = WARM_BLACK;
    visuals.faint_bg_color = LACE_BLACK;
    visuals.extreme_bg_color = WARM_BLACK;
    visuals.code_bg_color = WARM_BLACK;
    visuals.override_text_color = Some(IVORY);

    visuals.widgets.noninteractive.bg_fill = WARM_BLACK;
    visuals.widgets.noninteractive.weak_bg_fill = WARM_BLACK;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BRONZE_DARK);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, ORNAMENT_GOLD);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = LACE_BLACK;
    visuals.widgets.inactive.weak_bg_fill = LACE_BLACK;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BRONZE_DARK);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, IVORY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = CHARCOAL;
    visuals.widgets.hovered.weak_bg_fill = CHARCOAL;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, STAR_GOLD);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, HIGHLIGHT_GOLD);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = BRONZE_DARK;
    visuals.widgets.active.weak_bg_fill = BRONZE_DARK;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, HIGHLIGHT_GOLD);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, HIGHLIGHT_GOLD);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.selection.bg_fill = ANTIQUE_BRONZE;
    visuals.selection.stroke = Stroke::new(1.0, HIGHLIGHT_GOLD);
    visuals.window_stroke = Stroke::new(1.0, BRONZE_DARK);

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    ctx.set_style_of(egui::Theme::Dark, style);
    ctx.set_theme(egui::Theme::Dark);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_golden_tree_icon_decodes_cleanly() {
        let (rgba, width, height) = decode_icon().unwrap();
        assert_eq!((width, height), (256, 256));
        assert_eq!(rgba.len(), 256 * 256 * 4);
    }

    /// Every swatch here is one of the palette's, so a change there shows.
    #[test]
    fn the_swatches_are_the_palettes() {
        let json = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../varif-art/style/palette-v2.5.json"
        ));
        let swatches = [
            VOID_INK,
            WARM_BLACK,
            LACE_BLACK,
            CHARCOAL,
            BRONZE_DARK,
            ANTIQUE_BRONZE,
            ORNAMENT_GOLD,
            STAR_GOLD,
            HIGHLIGHT_GOLD,
            HEARTH_DARK,
            CLOAK_MID,
            CLOAK_BRIGHT,
            CLIFF_TEAL,
            BLUE_SHADE,
            BLUE_MID,
            SILVER_MID,
            PALE_SILVER,
            IVORY,
            VALLEY_GREEN,
        ];
        for c in swatches {
            let hex = format!("\"#{:02X}{:02X}{:02X}\"", c.r(), c.g(), c.b());
            assert!(json.contains(&hex), "{hex} is not in palette v2.5");
        }
    }
}
