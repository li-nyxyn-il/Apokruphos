//! The locked palette in Rust (Pixel Vista roadmap step 42, spec §3.1).
//!
//! The 3D view draws surfaces in exact palette colours. This module holds
//! what the GPU side will need for that, as plain data:
//!
//! - [`Palette`]: the 102 colours of `palette-v2.5.json`, read from
//!   `varif-art/style` and built into the program, with each colour's
//!   OKLab value, mode (core, day or night) and ramp.
//! - [`RampTable`]: the named ramps, dark to light, for index-space
//!   lighting (a material names a ramp and a base step, and light bands
//!   move along the ramp) and for ramp-bound effects (D19).
//! - [`PaletteLut`]: a 64³ RGB → palette index table per [`LightMode`],
//!   laid out as one 512 × 512 R8 texture. It picks colours with the same
//!   OKLab metric as `varif-art/tools/palette_check.py`, and the test
//!   checks both pick the same colour for a fixed sample set
//!   (`tests/data/palette-v2.5-nearest.txt`, written by
//!   `varif-art/tools/palette_fixture.py`).
//!
//! The surface pass draws with these: every 3D surface is a palette index
//! into a [`RampTable`].

use serde::Deserialize;

/// `palette-v2.5.json`, built into the program.
pub const PALETTE_JSON: &str = include_str!("../../../../../varif-art/style/palette-v2.5.json");

/// Which palette mode a colour belongs to (the file's `mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwatchMode {
    /// Shared by every light mode.
    Core,
    /// Daylight and landscape.
    Day,
    /// Night and celestia.
    Night,
}

/// The light a region is drawn in, each with its own LUT (spec §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LightMode {
    Day,
    Golden,
    Overcast,
    Night,
}

impl LightMode {
    pub const ALL: [LightMode; 4] = [
        LightMode::Day,
        LightMode::Golden,
        LightMode::Overcast,
        LightMode::Night,
    ];

    /// The colours this light may draw on: `palette_check.py`'s
    /// `ALLOWED_MODES`. Night floors may use the darker daylight steps.
    pub fn swatch_modes(self) -> &'static [SwatchMode] {
        match self {
            LightMode::Day | LightMode::Golden | LightMode::Overcast => {
                &[SwatchMode::Core, SwatchMode::Day]
            }
            LightMode::Night => &[SwatchMode::Core, SwatchMode::Night, SwatchMode::Day],
        }
    }
}

/// One colour of the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    pub name: String,
    pub rgb: [u8; 3],
    /// OKLab L, a, b, as `palette_check.py` computes it.
    pub oklab: [f64; 3],
    pub mode: SwatchMode,
    /// `M` (measured) or `A` (adjusted).
    pub mask: char,
    /// Its ramp, an index into [`RampTable::ramps`].
    pub ramp: usize,
    /// Its step on that ramp, 0 the darkest.
    pub step: usize,
}

/// A named ramp: the palette indices of its colours, dark to light.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ramp {
    pub name: String,
    pub steps: Vec<u8>,
}

/// Every ramp of the palette, in the order they first appear in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RampTable {
    pub ramps: Vec<Ramp>,
}

/// The locked palette: its colours in file order, so a colour's index is its
/// position in `palette-v2.5.json` (and `palette_check.py`'s `index`).
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub version: String,
    pub swatches: Vec<Swatch>,
    pub ramps: RampTable,
}

#[derive(Deserialize)]
struct PaletteFile {
    version: String,
    count: usize,
    cap: usize,
    #[serde(alias = "colors")]
    colours: Vec<ColourEntry>,
}

#[derive(Deserialize)]
struct ColourEntry {
    hex: String,
    name: String,
    mask: String,
    mode: String,
    ramp: String,
}

impl Palette {
    /// The palette built into the program.
    pub fn bundled() -> Palette {
        Palette::parse(PALETTE_JSON).expect("the built-in palette reads")
    }

    /// The index of the colour called `name`. The names come from the code,
    /// so one missing from the palette is a typo, and panics rather than
    /// paint swatch 0.
    pub fn swatch(&self, name: &str) -> u8 {
        let index = self
            .swatches
            .iter()
            .position(|s| s.name == name)
            .unwrap_or_else(|| panic!("no colour called {name:?} in the palette"));
        index as u8
    }

    /// Reads a palette file in the `palette-v2.x.json` form. Refuses a file
    /// whose count does not match its colours, that is over its cap, that
    /// repeats a colour, or whose ramps are split up, mix modes or do not
    /// run dark to light.
    pub fn parse(text: &str) -> Result<Palette, String> {
        let file: PaletteFile =
            serde_json::from_str(text).map_err(|error| format!("palette: {error}"))?;
        if file.colours.len() != file.count {
            return Err(format!(
                "palette: count says {}, but there are {} colours",
                file.count,
                file.colours.len()
            ));
        }
        if file.count > file.cap || file.count > usize::from(u8::MAX) + 1 {
            return Err(format!("palette: {} colours is over the cap", file.count));
        }
        let mut swatches: Vec<Swatch> = Vec::with_capacity(file.count);
        let mut ramps: Vec<Ramp> = Vec::new();
        for (index, entry) in file.colours.into_iter().enumerate() {
            let rgb = parse_hex(&entry.hex)?;
            if let Some(twin) = swatches.iter().find(|swatch| swatch.rgb == rgb) {
                return Err(format!(
                    "palette: {} repeats {}'s colour",
                    entry.name, twin.name
                ));
            }
            let mode = match entry.mode.as_str() {
                "core" => SwatchMode::Core,
                "day" => SwatchMode::Day,
                "night" => SwatchMode::Night,
                other => return Err(format!("palette: {} has mode {other}", entry.name)),
            };
            let mask = match entry.mask.as_str() {
                "M" => 'M',
                "A" => 'A',
                other => return Err(format!("palette: {} has mask {other}", entry.name)),
            };
            let ramp = match ramps.iter().position(|ramp| ramp.name == entry.ramp) {
                Some(ramp) if ramp + 1 == ramps.len() => ramp,
                Some(_) => {
                    return Err(format!(
                        "palette: ramp {} is split up ({} is apart from the rest)",
                        entry.ramp, entry.name
                    ))
                }
                None => {
                    ramps.push(Ramp {
                        name: entry.ramp.clone(),
                        steps: Vec::new(),
                    });
                    ramps.len() - 1
                }
            };
            let oklab = oklab(rgb);
            if let Some(&darker) = ramps[ramp].steps.last() {
                let darker = &swatches[usize::from(darker)];
                let modes_clash = matches!(
                    (darker.mode, mode),
                    (SwatchMode::Day, SwatchMode::Night) | (SwatchMode::Night, SwatchMode::Day)
                );
                if modes_clash {
                    return Err(format!("palette: ramp {} mixes modes", entry.ramp));
                }
                if darker.oklab[0] >= oklab[0] {
                    return Err(format!(
                        "palette: ramp {} does not run dark to light at {}",
                        entry.ramp, entry.name
                    ));
                }
            }
            let step = ramps[ramp].steps.len();
            ramps[ramp].steps.push(index as u8);
            swatches.push(Swatch {
                name: entry.name,
                rgb,
                oklab,
                mode,
                mask,
                ramp,
                step,
            });
        }
        Ok(Palette {
            version: file.version,
            swatches,
            ramps: RampTable { ramps },
        })
    }

    /// The index of the colour nearest `rgb` by OKLab distance, among the
    /// colours of `modes` (every colour when `modes` is empty). A tie goes
    /// to the earlier colour, as in `palette_check.py`.
    pub fn nearest(&self, rgb: [u8; 3], modes: &[SwatchMode]) -> u8 {
        let target = oklab(rgb);
        let mut best: Option<(usize, f64)> = None;
        for (index, swatch) in self.swatches.iter().enumerate() {
            if !modes.is_empty() && !modes.contains(&swatch.mode) {
                continue;
            }
            let distance = distance_squared(target, swatch.oklab);
            if best.is_none_or(|(_, nearest)| distance < nearest) {
                best = Some((index, distance));
            }
        }
        best.expect("the palette has colours in every mode").0 as u8
    }

    /// The colour `by` steps lighter (or darker, when negative) along
    /// `index`'s ramp, held at the ramp's ends.
    pub fn shift(&self, index: u8, by: i32) -> u8 {
        let swatch = &self.swatches[usize::from(index)];
        let steps = &self.ramps.ramps[swatch.ramp].steps;
        let last = steps.len() as i32 - 1;
        let step = (swatch.step as i32 + by).clamp(0, last);
        steps[step as usize]
    }
}

impl RampTable {
    /// The most steps any ramp has.
    pub fn longest(&self) -> usize {
        self.ramps
            .iter()
            .map(|ramp| ramp.steps.len())
            .max()
            .unwrap_or(0)
    }

    /// The table as an RGBA8 texture: one row per ramp, one texel per step,
    /// dark to light, with a short ramp's last step repeated to the
    /// [`longest`](Self::longest) width. Alpha holds the ramp's step count,
    /// so a shader knows where the real steps end.
    pub fn texture(&self, palette: &Palette) -> (u32, u32, Vec<u8>) {
        let width = self.longest();
        let mut texels = Vec::with_capacity(width * self.ramps.len() * 4);
        for ramp in &self.ramps {
            for step in 0..width {
                let index = ramp.steps[step.min(ramp.steps.len() - 1)];
                let [r, g, b] = palette.swatches[usize::from(index)].rgb;
                texels.extend_from_slice(&[r, g, b, ramp.steps.len() as u8]);
            }
        }
        (width as u32, self.ramps.len() as u32, texels)
    }
}

/// The bins along each axis of the LUT.
pub const LUT_SIDE: usize = 64;

/// The side of the square texture the LUT is laid out in: 8 × 8 slices of
/// 64 × 64.
pub const LUT_TEXTURE_SIDE: usize = 512;

/// A 64³ RGB → palette index table for one [`LightMode`] (spec §3.1).
///
/// Each channel's 0..=255 maps to 64 bins, bin `i` standing for the value
/// `round(i × 255 / 63)`, so bin 0 is 0 and bin 63 is 255. Each bin holds
/// the palette index nearest its colour, as [`Palette::nearest`] picks it.
/// The bins are coarser than the palette, so a palette colour need not map
/// to itself: surfaces are drawn in exact colours before the LUT
/// (index-space lighting), and the LUT only catches what blending leaves
/// between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteLut {
    pub mode: LightMode,
    /// Index `r + 64 g + 4096 b`, each 0..64.
    bins: Vec<u8>,
}

impl PaletteLut {
    /// Works out every bin. A few hundred milliseconds in a release build.
    pub fn bake(palette: &Palette, mode: LightMode) -> PaletteLut {
        let modes = mode.swatch_modes();
        let mut bins = vec![0; LUT_SIDE * LUT_SIDE * LUT_SIDE];
        for b in 0..LUT_SIDE {
            for g in 0..LUT_SIDE {
                for r in 0..LUT_SIDE {
                    let rgb = [bin_value(r), bin_value(g), bin_value(b)];
                    bins[r + LUT_SIDE * g + LUT_SIDE * LUT_SIDE * b] = palette.nearest(rgb, modes);
                }
            }
        }
        PaletteLut { mode, bins }
    }

    /// The palette index for `rgb`, through its bin.
    pub fn index(&self, rgb: [u8; 3]) -> u8 {
        let [r, g, b] = rgb.map(bin_of);
        self.bins[r + LUT_SIDE * g + LUT_SIDE * LUT_SIDE * b]
    }

    /// The texel of bin `(r, g, b)` in the 512 × 512 texture: blue picks
    /// the 64 × 64 slice (8 across, 8 down), red runs across it and green
    /// down it.
    pub fn texel(r: usize, g: usize, b: usize) -> (usize, usize) {
        let x = (b % 8) * LUT_SIDE + r;
        let y = (b / 8) * LUT_SIDE + g;
        (x, y)
    }

    /// The LUT as a 512 × 512 R8 texture, row by row.
    pub fn texture(&self) -> Vec<u8> {
        let mut texels = vec![0; LUT_TEXTURE_SIDE * LUT_TEXTURE_SIDE];
        for b in 0..LUT_SIDE {
            for g in 0..LUT_SIDE {
                for r in 0..LUT_SIDE {
                    let (x, y) = PaletteLut::texel(r, g, b);
                    texels[x + LUT_TEXTURE_SIDE * y] =
                        self.bins[r + LUT_SIDE * g + LUT_SIDE * LUT_SIDE * b];
                }
            }
        }
        texels
    }
}

/// The 0..=255 value bin `i` stands for: `round(i × 255 / 63)`.
pub fn bin_value(i: usize) -> u8 {
    ((i * 255 + 31) / 63) as u8
}

/// The bin a 0..=255 value falls in: the bin whose value is nearest.
pub fn bin_of(value: u8) -> usize {
    (usize::from(value) * 63 + 127) / 255
}

fn parse_hex(hex: &str) -> Result<[u8; 3], String> {
    let digits = hex
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6)
        .ok_or_else(|| format!("palette: {hex} is not #RRGGBB"))?;
    let channel = |at: usize| {
        u8::from_str_radix(&digits[at..at + 2], 16)
            .map_err(|_| format!("palette: {hex} is not #RRGGBB"))
    };
    Ok([channel(0)?, channel(2)?, channel(4)?])
}

/// sRGB to linear, as `palette_check.py`'s `_lin`.
fn linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// OKLab of an sRGB colour, with `palette_check.py`'s constants and steps.
pub fn oklab(rgb: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(linear);
    let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;
    let [l, m, s] = [l, m, s].map(|v: f64| v.abs().powf(1.0 / 3.0).copysign(v));
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn distance_squared(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEAREST: &str = include_str!("../../tests/data/palette-v2.5-nearest.txt");

    /// The fixture's samples: colour, then the index `palette_check.py`
    /// picks for day, night and every colour.
    fn samples() -> Vec<([u8; 3], [u8; 3])> {
        NEAREST
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| {
                let mut words = line.split_whitespace();
                let rgb = parse_hex(&format!("#{}", words.next().unwrap())).unwrap();
                let picks: Vec<u8> = words.map(|word| word.parse().unwrap()).collect();
                (rgb, [picks[0], picks[1], picks[2]])
            })
            .collect()
    }

    #[test]
    fn the_bundled_palette_is_v2_5() {
        let palette = Palette::bundled();
        assert_eq!(palette.version, "2.5");
        assert_eq!(palette.swatches.len(), 102);
        let count = |mode| palette.swatches.iter().filter(|s| s.mode == mode).count();
        assert_eq!(count(SwatchMode::Core), 44);
        assert_eq!(count(SwatchMode::Day), 53);
        assert_eq!(count(SwatchMode::Night), 5);
        assert_eq!(palette.swatches[0].name, "Void Ink");
        assert_eq!(palette.swatches[0].rgb, [0x07, 0x08, 0x0E]);
        let scree = &palette.swatches[usize::from(palette.swatch("Alpine Scree"))];
        assert_eq!(scree.rgb, [0x83, 0x88, 0x8E]);
        assert_eq!(scree.mode, SwatchMode::Day);
        assert_eq!(palette.ramps.ramps[scree.ramp].name, "Cut stone");
        // White gold runs from its shade through its lit step to the pearl.
        let gold = palette.swatch("White Gold");
        assert_eq!(palette.shift(gold, 1), palette.swatch("White Gold Lit"));
        assert_eq!(palette.shift(gold, 2), palette.swatch("Pearl White"));
    }

    /// Done when (Pixel Vista roadmap step 42): Rust and `palette_check.py`
    /// pick the same colour for a fixed sample set. Every colour is its own
    /// nearest.
    #[test]
    fn rust_and_palette_check_pick_the_same_colours() {
        let palette = Palette::bundled();
        let samples = samples();
        assert_eq!(samples.len(), 870);
        for (rgb, [day, night, all]) in samples {
            let day_modes = LightMode::Day.swatch_modes();
            let night_modes = LightMode::Night.swatch_modes();
            assert_eq!(palette.nearest(rgb, day_modes), day, "day, {rgb:?}");
            assert_eq!(palette.nearest(rgb, night_modes), night, "night, {rgb:?}");
            assert_eq!(palette.nearest(rgb, &[]), all, "every colour, {rgb:?}");
        }
        // Every colour of the palette is its own nearest.
        for (index, swatch) in palette.swatches.iter().enumerate() {
            assert_eq!(usize::from(palette.nearest(swatch.rgb, &[])), index);
        }
    }

    #[test]
    fn the_ramps_run_dark_to_light_and_hold_every_colour_once() {
        let palette = Palette::bundled();
        let ramps = &palette.ramps.ramps;
        assert_eq!(ramps.len(), 34);
        assert_eq!(palette.ramps.longest(), 5);
        let mut seen = vec![false; palette.swatches.len()];
        for (r, ramp) in ramps.iter().enumerate() {
            for (step, &index) in ramp.steps.iter().enumerate() {
                let swatch = &palette.swatches[usize::from(index)];
                assert_eq!((swatch.ramp, swatch.step), (r, step));
                assert!(!seen[usize::from(index)]);
                seen[usize::from(index)] = true;
            }
            for pair in ramp.steps.windows(2) {
                let [dark, light] =
                    [pair[0], pair[1]].map(|i| palette.swatches[usize::from(i)].oklab[0]);
                assert!(dark < light, "{}", ramp.name);
            }
        }
        assert!(seen.iter().all(|&s| s));
        let gold = ramps
            .iter()
            .find(|ramp| ramp.name == "Gold / bronze")
            .unwrap();
        let names: Vec<&str> = gold
            .steps
            .iter()
            .map(|&i| palette.swatches[usize::from(i)].name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "Bronze Dark",
                "Antique Bronze",
                "Ornament Gold",
                "Star Gold",
                "Highlight Gold"
            ]
        );
    }

    #[test]
    fn a_shift_moves_along_the_ramp_and_stops_at_its_ends() {
        let palette = Palette::bundled();
        let star_gold = palette.nearest([0xD6, 0xAA, 0x5C], &[]);
        let name = |index: u8| palette.swatches[usize::from(index)].name.as_str();
        assert_eq!(name(palette.shift(star_gold, -1)), "Ornament Gold");
        assert_eq!(name(palette.shift(star_gold, 1)), "Highlight Gold");
        assert_eq!(name(palette.shift(star_gold, 9)), "Highlight Gold");
        assert_eq!(name(palette.shift(star_gold, -9)), "Bronze Dark");
    }

    #[test]
    fn the_ramp_texture_has_a_row_per_ramp() {
        let palette = Palette::bundled();
        let (width, height, texels) = palette.ramps.texture(&palette);
        assert_eq!((width, height), (5, 34));
        assert_eq!(texels.len(), 5 * 34 * 4);
        // Row 0 is "Night black / void": four steps, the last repeated.
        assert_eq!(&texels[0..4], &[0x07, 0x08, 0x0E, 4]);
        assert_eq!(&texels[12..16], &texels[16..20]);
    }

    #[test]
    fn the_bins_cover_0_to_255() {
        assert_eq!(bin_value(0), 0);
        assert_eq!(bin_value(63), 255);
        for i in 0..LUT_SIDE {
            assert_eq!(bin_of(bin_value(i)), i);
        }
        for value in 0..=255u8 {
            let bin = bin_of(value);
            let here = i32::from(bin_value(bin)) - i32::from(value);
            assert!(here.abs() <= 2, "{value} falls in bin {bin}");
        }
    }

    /// Each light mode bakes a LUT of its own colours, laid out as a 512
    /// square texture of 8 × 8 slices.
    #[test]
    fn each_light_mode_bakes_a_lut_of_its_own_colours() {
        let palette = Palette::bundled();
        let day = PaletteLut::bake(&palette, LightMode::Day);
        let night = PaletteLut::bake(&palette, LightMode::Night);
        assert_ne!(day, night);
        for lut in [&day, &night] {
            let modes = lut.mode.swatch_modes();
            for &index in &lut.bins {
                assert!(modes.contains(&palette.swatches[usize::from(index)].mode));
            }
        }
        // Each bin holds the nearest colour to the value it stands for.
        for (rgb, [day_pick, night_pick, _]) in samples().into_iter().take(64) {
            let binned = rgb.map(|value| bin_value(bin_of(value)));
            assert_eq!(
                day.index(rgb),
                palette.nearest(binned, LightMode::Day.swatch_modes())
            );
            assert_eq!(
                night.index(rgb),
                palette.nearest(binned, LightMode::Night.swatch_modes())
            );
            if binned == rgb {
                assert_eq!((day.index(rgb), night.index(rgb)), (day_pick, night_pick));
            }
        }
        // Golden and overcast draw on the day colours.
        assert_eq!(PaletteLut::bake(&palette, LightMode::Golden).bins, day.bins);

        // The texture is 512 square, in 8 × 8 slices.
        let texture = day.texture();
        assert_eq!(texture.len(), 512 * 512);
        assert_eq!(PaletteLut::texel(0, 0, 0), (0, 0));
        assert_eq!(PaletteLut::texel(63, 63, 63), (511, 511));
        assert_eq!(PaletteLut::texel(5, 7, 9), (64 + 5, 64 + 7));
        for (r, g, b) in [(0, 0, 0), (63, 0, 0), (10, 20, 30), (63, 63, 63)] {
            let (x, y) = PaletteLut::texel(r, g, b);
            let rgb = [bin_value(r), bin_value(g), bin_value(b)];
            assert_eq!(texture[x + 512 * y], day.index(rgb));
        }
    }

    #[test]
    fn a_broken_palette_file_is_refused() {
        let file = |colours: &str, count: usize| {
            format!(
                r#"{{"version":"t","date":"","count":{count},"cap":100,"colours":[{colours}]}}"#
            )
        };
        let colour = |hex: &str, mode: &str, ramp: &str| {
            format!(
                r#"{{"hex":"{hex}","name":"{hex}","mask":"M","mode":"{mode}","ramp":"{ramp}"}}"#
            )
        };
        let good = [
            colour("#000000", "core", "a"),
            colour("#FFFFFF", "core", "a"),
        ]
        .join(",");
        assert!(Palette::parse(&file(&good, 2)).is_ok());
        assert!(Palette::parse(&file(&good, 3)).is_err());
        let twice = [
            colour("#000000", "core", "a"),
            colour("#000000", "core", "b"),
        ]
        .join(",");
        assert!(Palette::parse(&file(&twice, 2)).is_err());
        let backwards = [
            colour("#FFFFFF", "core", "a"),
            colour("#000000", "core", "a"),
        ]
        .join(",");
        assert!(Palette::parse(&file(&backwards, 2)).is_err());
        let split = [
            colour("#000000", "core", "a"),
            colour("#808080", "core", "b"),
            colour("#FFFFFF", "core", "a"),
        ]
        .join(",");
        assert!(Palette::parse(&file(&split, 3)).is_err());
        let core_and_day = [
            colour("#000000", "core", "a"),
            colour("#FFFFFF", "day", "a"),
        ]
        .join(",");
        assert!(Palette::parse(&file(&core_and_day, 2)).is_ok());
        let mixed = [
            colour("#000000", "day", "a"),
            colour("#FFFFFF", "night", "a"),
        ]
        .join(",");
        assert!(Palette::parse(&file(&mixed, 2)).is_err());
        assert!(Palette::parse(&file(&colour("#12345", "core", "a"), 1)).is_err());
    }
}
