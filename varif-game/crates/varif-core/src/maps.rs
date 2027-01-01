//! The authored height and biome maps (C2 step 26): Casimir's painted
//! inputs that the chunk generator reads.
//!
//! - **Height map:** a 16-bit greyscale PNG, linear, black at sea level, at a
//!   whole multiple of the strategic map (the real sculpt is 4x, 11,080 x
//!   9,264). Its sidecar gives the grey value of sea level and the real height
//!   of white, so the core knows how tall one grey level is.
//! - **Biome map:** an indexed-colour PNG on the same grid, one colour per
//!   biome. A pixel's biome is found by its colour in the biome table, never by
//!   its raw palette index, since an image editor may reorder the palette.
//! - **Biome table:** the 12 biomes of Biomes (Design), signed off by Casimir
//!   on 7 Dec 2026, with their map colours, and the colour of sea or unpainted
//!   land.
//! - **Overlay map:** optional, `overlay.png`. Farmland and marsh lie over the
//!   biomes and are not biomes (Casimir, 21 Dec 2026). It is an indexed-colour
//!   PNG of the biome map's size and place, one colour per overlay of the biome
//!   table. An overlay changes what is scattered and the ground's colour, and
//!   nothing else. With no file there are no overlays.
//!
//! Either map may cover only a rectangle of the world: its sidecar then gives
//! its scale and its offset, in its own pixels from the top-left of the
//! world. With no scale in the sidecar, the map must cover the whole world,
//! and its scale is worked out from its size.
//!
//! A map's scale must divide [`CELLS_PER_MAP_CELL`] (744), so that each of its
//! pixels is a whole number of world cells: 1, 2, 3, 4, 6, 8, 12 or 24 (and
//! some larger). Everything here is integers, so every machine reads the
//! same heights.

use crate::data::WorldFile;
use crate::edits::TerrainEdits;
use crate::knowledge::MapCell;
use crate::landforms::Landforms;
use crate::packed_heights::unpack;
use crate::space::{WorldCell, CELLS_PER_MAP_CELL, MAP_HEIGHT, MAP_WIDTH};
use crate::streams::{KeepClear, Streams};
use crate::water::{Banks, Water, WaterData};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::Cursor;
use std::sync::Arc;

/// The real height of one height step, in metres. Decided 1 Dec 2026: a cell
/// is about 2 m and a step about 1 m (Bevy world page, 5b).
pub const STEP_METRES: u32 = 1;

/// The largest decoded image the loaders accept, in bytes: room for the full
/// 4x sculpt (about 205 MB) and an 8x one.
const MAX_IMAGE_BYTES: usize = 1 << 30;

/// The files of a maps folder, such as `data/world/maps`.
pub const HEIGHT_PNG: &str = "height.png";
pub const HEIGHT_SIDECAR: &str = "height.ron";
pub const BIOME_PNG: &str = "biome.png";
pub const BIOME_SIDECAR: &str = "biome.ron";
pub const BIOME_TABLE: &str = "biome_table.ron";
/// The overlay map, which a maps folder may leave out.
pub const OVERLAY_PNG: &str = "overlay.png";
/// The streams `varif survey-water` worked out from the height map, which a
/// maps folder may leave out.
pub const STREAMS_FILE: &str = "streams.bin";
/// The landforms file's name in the maps folder, where there is one.
pub const LANDFORMS: &str = "landforms.ron";

/// What is wrong with a map, its sidecar or the biome table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapError {
    /// A file could not be read.
    Io { file: String, message: String },
    /// A file is not a PNG the decoder can read.
    Png { file: String, message: String },
    /// A sidecar or the biome table is not valid RON of the right shape.
    Parse { file: String, message: String },
    /// The streams were not worked out for a map like this.
    BadStreams { message: String },
    /// The height map packed for the web build is cut short.
    Packed { file: String },
    /// The height map is not 16-bit greyscale.
    NotGrey16 { file: String, found: String },
    /// The biome or overlay map is not an indexed-colour PNG.
    NotIndexed { file: String, found: String },
    /// A map with no scale in its sidecar is not the whole strategic map at a
    /// whole multiple of 2770 x 2316.
    WrongSize {
        file: String,
        width: u32,
        height: u32,
    },
    /// A map's scale does not divide 744, so its pixels would not be whole
    /// world cells.
    ScaleOffCells { file: String, scale: u32 },
    /// A map's rectangle runs past the edge of the world, or is empty.
    OffTheWorld {
        file: String,
        offset: (u32, u32),
        width: u32,
        height: u32,
        scale: u32,
    },
    /// A pixel of the biome or overlay map has a colour the biome table does
    /// not have for it.
    UnknownColour {
        file: String,
        colour: String,
        x: u32,
        y: u32,
    },
    /// The height sidecar's numbers make no sense.
    BadHeightSidecar { file: String, message: String },
    /// The biome table has a bad colour, or two biomes or two overlays share
    /// a key or colour.
    BadTable { message: String },
    /// The landforms file cannot be read, or a gorge or butte in it is wrong.
    BadLandforms { message: String },
    /// The height and biome maps are not on the same grid.
    GridsDiffer { height: MapGrid, biome: MapGrid },
    /// The overlay map is not the size of the biome map.
    OverlaySize {
        width: u32,
        height: u32,
        biome: MapGrid,
    },
}

impl fmt::Display for MapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MapError::Io { file, message } => write!(f, "{file}: {message}"),
            MapError::Png { file, message } => write!(f, "{file}: not a readable PNG: {message}"),
            MapError::Parse { file, message } => write!(f, "{file}: {message}"),
            MapError::BadStreams { message } => write!(f, "{STREAMS_FILE}: {message}"),
            MapError::Packed { file } => write!(f, "{file}: the packed copy of it is cut short"),
            MapError::NotGrey16 { file, found } => write!(
                f,
                "{file}: the height map must be a 16-bit greyscale PNG, but it is {found}"
            ),
            MapError::NotIndexed { file, found } => write!(
                f,
                "{file}: the map must be an indexed-colour PNG, but it is {found}"
            ),
            MapError::WrongSize {
                file,
                width,
                height,
            } => write!(
                f,
                "{file}: {width} x {height} is not a whole multiple of the strategic map ({MAP_WIDTH} x {MAP_HEIGHT}); give a scale and offset in the sidecar if it covers only part of the world"
            ),
            MapError::ScaleOffCells { file, scale } => write!(
                f,
                "{file}: a scale of {scale} does not divide {CELLS_PER_MAP_CELL}, so its pixels would not be whole world cells; use 1, 2, 3, 4, 6, 8, 12 or 24"
            ),
            MapError::OffTheWorld {
                file,
                offset,
                width,
                height,
                scale,
            } => write!(
                f,
                "{file}: {width} x {height} pixels at offset ({}, {}) runs past the edge of the world, which is {} x {} pixels at scale {scale}",
                offset.0,
                offset.1,
                MAP_WIDTH * scale,
                MAP_HEIGHT * scale
            ),
            MapError::UnknownColour { file, colour, x, y } => write!(
                f,
                "{file}: the pixel at ({x}, {y}) is {colour}, which is no {} in the biome table",
                if file == OVERLAY_PNG { "overlay" } else { "biome" }
            ),
            MapError::BadHeightSidecar { file, message } => write!(f, "{file}: {message}"),
            MapError::BadTable { message } => write!(f, "{BIOME_TABLE}: {message}"),
            MapError::BadLandforms { message } => write!(f, "{LANDFORMS}: {message}"),
            MapError::GridsDiffer { height, biome } => write!(
                f,
                "the height and biome maps must be on the same grid, but the height map is {height} and the biome map is {biome}"
            ),
            MapError::OverlaySize {
                width,
                height,
                biome,
            } => write!(
                f,
                "{OVERLAY_PNG}: the overlay map must be the size of the biome map, {} x {}, but it is {width} x {height}",
                biome.width, biome.height
            ),
        }
    }
}

impl std::error::Error for MapError {}

/// Where a map's pixels sit in the world: its scale (pixels to a map cell,
/// along each side), its offset in its own pixels from the world's top-left,
/// and its size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapGrid {
    pub scale: u32,
    pub offset: (u32, u32),
    pub width: u32,
    pub height: u32,
}

impl fmt::Display for MapGrid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} x {} at scale {} and offset ({}, {})",
            self.width, self.height, self.scale, self.offset.0, self.offset.1
        )
    }
}

impl MapGrid {
    /// A grid for a map of `width` by `height` pixels, with the scale and
    /// offset its sidecar gives (`file` names it in errors). With no scale,
    /// the map must cover the whole world and its scale comes from its size.
    pub fn new(
        file: &str,
        scale: Option<u32>,
        offset: (u32, u32),
        width: u32,
        height: u32,
    ) -> Result<MapGrid, MapError> {
        let scale = match scale {
            Some(scale) => scale,
            None => {
                let whole = offset == (0, 0)
                    && width > 0
                    && width.is_multiple_of(MAP_WIDTH)
                    && height.is_multiple_of(MAP_HEIGHT)
                    && width / MAP_WIDTH == height / MAP_HEIGHT;
                if !whole {
                    return Err(MapError::WrongSize {
                        file: file.to_string(),
                        width,
                        height,
                    });
                }
                width / MAP_WIDTH
            }
        };
        if scale == 0 || !(CELLS_PER_MAP_CELL as u32).is_multiple_of(scale) {
            return Err(MapError::ScaleOffCells {
                file: file.to_string(),
                scale,
            });
        }
        let fits = |start: u32, len: u32, world: u32| {
            len > 0 && u64::from(start) + u64::from(len) <= u64::from(world) * u64::from(scale)
        };
        if !fits(offset.0, width, MAP_WIDTH) || !fits(offset.1, height, MAP_HEIGHT) {
            return Err(MapError::OffTheWorld {
                file: file.to_string(),
                offset,
                width,
                height,
                scale,
            });
        }
        Ok(MapGrid {
            scale,
            offset,
            width,
            height,
        })
    }

    /// World cells to one of this map's pixels, along each side: 744 at 1x,
    /// 186 at 4x.
    pub fn cells_per_pixel(&self) -> i32 {
        CELLS_PER_MAP_CELL / self.scale as i32
    }

    /// The pixel of this map that holds a world cell, or `None` outside it.
    pub fn pixel_of(&self, cell: WorldCell) -> Option<(u32, u32)> {
        let per = self.cells_per_pixel();
        let x = i64::from(cell.x.div_euclid(per)) - i64::from(self.offset.0);
        let y = i64::from(cell.y.div_euclid(per)) - i64::from(self.offset.1);
        let inside =
            (0..i64::from(self.width)).contains(&x) && (0..i64::from(self.height)).contains(&y);
        inside.then_some((x as u32, y as u32))
    }

    /// The top-left world cell of one of this map's pixels.
    pub fn pixel_origin(&self, x: u32, y: u32) -> WorldCell {
        let per = self.cells_per_pixel();
        WorldCell::new(
            (x + self.offset.0) as i32 * per,
            (y + self.offset.1) as i32 * per,
        )
    }

    /// The pixel at the top-left of a map cell (a strategic-map pixel), or
    /// `None` if this map does not cover it.
    pub fn pixel_of_map_cell(&self, cell: MapCell) -> Option<(u32, u32)> {
        self.pixel_of(crate::space::map_cell_origin(cell))
    }

    fn index(&self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }
}

/// The sidecar of the height map, `height.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeightSidecar {
    /// Pixels to a strategic-map pixel, along each side. Leave out for a map
    /// of the whole world, whose scale comes from its size.
    #[serde(default)]
    pub scale: Option<u32>,
    /// Where the map's top-left pixel is, in its own pixels from the world's
    /// top-left. `(0, 0)` for a map of the whole world.
    #[serde(default)]
    pub offset: (u32, u32),
    /// The grey value of sea level: 0 when black is sea level.
    #[serde(default)]
    pub sea_level: u16,
    /// How many metres above sea level white (65535) stands for.
    pub white_metres: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

impl HeightSidecar {
    /// Reads the sidecar from its text and checks its numbers.
    fn from_text(text: &str) -> Result<HeightSidecar, MapError> {
        let sidecar: HeightSidecar = ron::from_str(text).map_err(|e| MapError::Parse {
            file: HEIGHT_SIDECAR.to_string(),
            message: e.to_string(),
        })?;
        if sidecar.white_metres == 0 || sidecar.sea_level == u16::MAX {
            return Err(MapError::BadHeightSidecar {
                file: HEIGHT_SIDECAR.to_string(),
                message: "white_metres must be above 0, and sea_level below 65535".to_string(),
            });
        }
        Ok(sidecar)
    }
}

/// The sidecar of the biome map, `biome.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiomeSidecar {
    #[serde(default)]
    pub scale: Option<u32>,
    #[serde(default)]
    pub offset: (u32, u32),
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

/// One biome and the colour it is painted in on the biome map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Biome {
    pub key: String,
    pub name: String,
    /// `#RRGGBB`.
    pub colour: String,
    /// True for a mountain biome: the generator lays its full macro relief
    /// (Pixel Vista spec D2, roadmap step 56) over it whatever its painted
    /// height and slope. Left out of the file when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mountain: bool,
    /// The height above sea level, in metres, from which wraiths walk in this
    /// biome. A biome whose lowest ground is already high sets its own; left
    /// out, it is [`crate::combat::MOUNTAIN_ELEVATION`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wraiths_from: Option<u32>,
    /// How much of a stream its rain makes, in hundredths of what falls on
    /// green country; 100 where it is left out. `varif survey-water` reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runoff: Option<u32>,
}

/// One overlay, such as farmland, and its colour on the overlay map, which is
/// also the colour its ground is drawn in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overlay {
    pub key: String,
    pub name: String,
    /// `#RRGGBB`.
    pub colour: String,
}

/// The biome table, `biome_table.ron`: the colour of sea or unpainted land,
/// and each biome and overlay with its colour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiomeTable {
    /// `#RRGGBB` for sea and unpainted land, which is no biome.
    pub unpainted: String,
    pub biomes: Vec<Biome>,
    /// What the overlay map can lay over the biomes. Its `unpainted` pixels
    /// have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<Overlay>,
}

impl BiomeTable {
    /// Reads the text of a biome table, and checks that every colour is
    /// `#RRGGBB`, and that no two biomes, and no two overlays, share a key
    /// or a colour.
    pub fn from_text(text: &str) -> Result<BiomeTable, MapError> {
        let table: BiomeTable = ron::from_str(text).map_err(|e| MapError::Parse {
            file: BIOME_TABLE.to_string(),
            message: e.to_string(),
        })?;
        table.colours()?;
        table.overlay_colours()?;
        let mut keys = std::collections::BTreeSet::new();
        for biome in &table.biomes {
            if !keys.insert(biome.key.as_str()) {
                return Err(MapError::BadTable {
                    message: format!("two biomes have the key \"{}\"", biome.key),
                });
            }
        }
        keys.clear();
        for overlay in &table.overlays {
            if !keys.insert(overlay.key.as_str()) {
                return Err(MapError::BadTable {
                    message: format!("two overlays have the key \"{}\"", overlay.key),
                });
            }
        }
        Ok(table)
    }

    /// The table's colours: unpainted first, then each biome in order.
    fn colours(&self) -> Result<Vec<[u8; 3]>, MapError> {
        let biomes = self.biomes.iter().map(|b| (&b.key, &b.colour));
        self.distinct_colours("biome", biomes)
    }

    /// The overlay map's colours: unpainted first, then each overlay in
    /// order.
    fn overlay_colours(&self) -> Result<Vec<[u8; 3]>, MapError> {
        let overlays = self.overlays.iter().map(|o| (&o.key, &o.colour));
        self.distinct_colours("overlay", overlays)
    }

    fn distinct_colours<'a>(
        &self,
        kind: &str,
        entries: impl Iterator<Item = (&'a String, &'a String)>,
    ) -> Result<Vec<[u8; 3]>, MapError> {
        let mut colours = vec![parse_colour(&self.unpainted)?];
        for (key, text) in entries {
            let colour = parse_colour(text)?;
            if colours.contains(&colour) {
                return Err(MapError::BadTable {
                    message: format!(
                        "the {kind} \"{key}\" has the colour {text}, which is already taken"
                    ),
                });
            }
            colours.push(colour);
        }
        Ok(colours)
    }

    /// The height in metres from which wraiths walk in the biome at this
    /// place in the table.
    pub fn wraiths_from(&self, biome: Option<usize>) -> u32 {
        biome
            .and_then(|b| self.biomes.get(b)?.wraiths_from)
            .unwrap_or(crate::combat::MOUNTAIN_ELEVATION)
    }

    /// The biome with this key, and its place in the table.
    pub fn find(&self, key: &str) -> Option<usize> {
        self.biomes.iter().position(|b| b.key == key)
    }

    /// The place in the table of the overlay with this key.
    pub fn find_overlay(&self, key: &str) -> Option<usize> {
        self.overlays.iter().position(|o| o.key == key)
    }
}

fn parse_colour(text: &str) -> Result<[u8; 3], MapError> {
    let bad = || MapError::BadTable {
        message: format!("\"{text}\" is not a colour of the form #RRGGBB"),
    };
    let hex = text.strip_prefix('#').ok_or_else(bad)?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad());
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad());
    Ok([byte(0)?, byte(2)?, byte(4)?])
}

fn colour_text(colour: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", colour[0], colour[1], colour[2])
}

/// The height map: one 16-bit grey value per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeightMap {
    pub grid: MapGrid,
    pub sea_level: u16,
    pub white_metres: u32,
    /// Shared, so that a copy of the maps for another thread costs nothing.
    grey: Arc<Vec<u16>>,
}

impl HeightMap {
    /// A height map from its grey values, a row at a time from the top.
    pub fn new(grid: MapGrid, sea_level: u16, white_metres: u32, grey: Vec<u16>) -> HeightMap {
        assert_eq!(grey.len(), grid.width as usize * grid.height as usize);
        HeightMap {
            grid,
            sea_level,
            white_metres,
            grey: Arc::new(grey),
        }
    }

    /// Reads a height map from the bytes of its PNG and the text of its
    /// sidecar.
    pub fn from_png(png_bytes: &[u8], sidecar: &str) -> Result<HeightMap, MapError> {
        let sidecar = HeightSidecar::from_text(sidecar)?;
        let (width, height, grey) = grey16(png_bytes)?;
        HeightMap::placed(width, height, grey, &sidecar)
    }

    /// Reads a height map from the bytes [`crate::packed_heights::pack`] made
    /// of its PNG and the text of its sidecar: the same map, value for value,
    /// as [`HeightMap::from_png`] reads from the PNG itself.
    pub fn from_packed(packed: &[u8], sidecar: &str) -> Result<HeightMap, MapError> {
        let sidecar = HeightSidecar::from_text(sidecar)?;
        let (width, height, grey) = unpack(packed).ok_or_else(|| MapError::Packed {
            file: HEIGHT_PNG.to_string(),
        })?;
        HeightMap::placed(width, height, grey, &sidecar)
    }

    /// The map of `grey` where `sidecar` puts it.
    fn placed(
        width: u32,
        height: u32,
        grey: Vec<u16>,
        sidecar: &HeightSidecar,
    ) -> Result<HeightMap, MapError> {
        let grid = MapGrid::new(HEIGHT_PNG, sidecar.scale, sidecar.offset, width, height)?;
        Ok(HeightMap::new(
            grid,
            sidecar.sea_level,
            sidecar.white_metres,
            grey,
        ))
    }

    /// The grey value of a pixel.
    pub fn grey(&self, x: u32, y: u32) -> u16 {
        self.grey[self.grid.index(x, y)]
    }

    /// The height of a pixel above sea level, in whole metres (rounded to
    /// the nearest; below sea level is negative).
    pub fn metres(&self, x: u32, y: u32) -> i32 {
        let above = i64::from(self.grey(x, y)) - i64::from(self.sea_level);
        let span = i64::from(u16::MAX - self.sea_level);
        let scaled = above * i64::from(self.white_metres);
        ((2 * scaled + span).div_euclid(2 * span)) as i32
    }

    /// The height of a pixel in height steps above sea level.
    pub fn steps(&self, x: u32, y: u32) -> i32 {
        self.metres(x, y).div_euclid(STEP_METRES as i32)
    }

    /// The grey value that stands for `metres` above sea level, rounded to
    /// the nearest and kept inside 0 to 65535.
    pub fn grey_for(sea_level: u16, white_metres: u32, metres: i32) -> u16 {
        let span = i64::from(u16::MAX - sea_level);
        let scaled = i64::from(metres) * span;
        let above = (2 * scaled + i64::from(white_metres)).div_euclid(2 * i64::from(white_metres));
        (i64::from(sea_level) + above).clamp(0, i64::from(u16::MAX)) as u16
    }

    /// The map as a 16-bit greyscale PNG. The same map gives the same bytes
    /// on every run and every machine.
    pub fn to_png(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.grey.len() * 2);
        for value in self.grey.iter() {
            data.extend_from_slice(&value.to_be_bytes());
        }
        encode(
            &self.grid,
            png::ColorType::Grayscale,
            png::BitDepth::Sixteen,
            None,
            &data,
        )
    }
}

/// The biome map: for each pixel, a biome in the table or none (sea or
/// unpainted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiomeMap {
    pub grid: MapGrid,
    /// 0 for none, otherwise one more than the biome's place in the table.
    cells: Arc<Vec<u8>>,
}

impl BiomeMap {
    /// A biome map from each pixel's biome (its place in the table, or
    /// `None`), a row at a time from the top.
    pub fn new(grid: MapGrid, biomes: &[Option<usize>]) -> BiomeMap {
        assert_eq!(biomes.len(), grid.width as usize * grid.height as usize);
        let cells = biomes
            .iter()
            .map(|b| b.map_or(0, |i| u8::try_from(i + 1).expect("at most 255 biomes")))
            .collect();
        BiomeMap {
            grid,
            cells: Arc::new(cells),
        }
    }

    /// Reads a biome map from the bytes of its PNG and the text of its
    /// sidecar, finding each pixel's biome by its colour in `table`.
    pub fn from_png(
        png_bytes: &[u8],
        sidecar: &str,
        table: &BiomeTable,
    ) -> Result<BiomeMap, MapError> {
        let sidecar: BiomeSidecar = ron::from_str(sidecar).map_err(|e| MapError::Parse {
            file: BIOME_SIDECAR.to_string(),
            message: e.to_string(),
        })?;
        let image = decode(BIOME_PNG, png_bytes)?;
        let grid = MapGrid::new(
            BIOME_PNG,
            sidecar.scale,
            sidecar.offset,
            image.width,
            image.height,
        )?;
        let cells = indexed_cells(BIOME_PNG, &image, &table.colours()?)?;
        Ok(BiomeMap {
            grid,
            cells: Arc::new(cells),
        })
    }

    /// The biome of a pixel, by its place in the table, or `None` for sea or
    /// unpainted land.
    pub fn biome(&self, x: u32, y: u32) -> Option<usize> {
        self.cells[self.grid.index(x, y)]
            .checked_sub(1)
            .map(usize::from)
    }

    /// The map as an 8-bit indexed PNG whose palette is the table's colours
    /// in order, unpainted first. The same map gives the same bytes on every
    /// run and every machine.
    pub fn to_png(&self, table: &BiomeTable) -> Result<Vec<u8>, MapError> {
        let palette: Vec<u8> = table.colours()?.into_iter().flatten().collect();
        Ok(encode(
            &self.grid,
            png::ColorType::Indexed,
            png::BitDepth::Eight,
            Some(palette),
            &self.cells,
        ))
    }
}

/// The overlay map: for each pixel of the biome map's grid, an overlay in the
/// table or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayMap {
    pub grid: MapGrid,
    /// 0 for none, otherwise one more than the overlay's place in the table.
    cells: Arc<Vec<u8>>,
}

impl OverlayMap {
    /// Reads an overlay map from the bytes of its PNG, finding each pixel's
    /// overlay by its colour in `table`. It has no sidecar: it lies on
    /// `biome`, the biome map's grid, and must be of its size.
    pub fn from_png(
        png_bytes: &[u8],
        biome: MapGrid,
        table: &BiomeTable,
    ) -> Result<OverlayMap, MapError> {
        let image = decode(OVERLAY_PNG, png_bytes)?;
        if (image.width, image.height) != (biome.width, biome.height) {
            return Err(MapError::OverlaySize {
                width: image.width,
                height: image.height,
                biome,
            });
        }
        let cells = indexed_cells(OVERLAY_PNG, &image, &table.overlay_colours()?)?;
        Ok(OverlayMap {
            grid: biome,
            cells: Arc::new(cells),
        })
    }

    /// The overlay of a pixel, by its place in the table, if it has one.
    pub fn overlay(&self, x: u32, y: u32) -> Option<usize> {
        self.cells[self.grid.index(x, y)]
            .checked_sub(1)
            .map(usize::from)
    }
}

/// The height map, the biome map and the biome table, on one grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldMaps {
    pub height: HeightMap,
    pub biome: BiomeMap,
    pub table: BiomeTable,
    /// Farmland and marsh, where the maps folder has an overlay map
    /// ([`WorldMaps::with_overlay`]).
    pub overlay: Option<OverlayMap>,
    /// Hand-made corrections to the generated ground (roadmap step 67),
    /// read against `table`. Empty unless [`WorldMaps::with_edits`] adds
    /// some, and empty edits change nothing.
    pub edits: TerrainEdits,
    /// Rivers and lakes, from the world file. Empty unless
    /// [`WorldMaps::with_water`] adds some, and none change nothing.
    pub water: Water,
    /// The streams, rivers and ponds worked out from the height map
    /// ([`crate::streams`]), where the maps folder has them.
    pub streams: Streams,
    /// Gorges and buttes, too fine for the height map. Empty unless
    /// [`WorldMaps::with_landforms`] adds some, and none change nothing.
    pub landforms: Landforms,
}

impl WorldMaps {
    /// Reads all three from their bytes and texts, and checks that the two
    /// maps are on the same grid.
    pub fn from_parts(
        height_png: &[u8],
        height_sidecar: &str,
        biome_png: &[u8],
        biome_sidecar: &str,
        table: &str,
    ) -> Result<WorldMaps, MapError> {
        let height = HeightMap::from_png(height_png, height_sidecar)?;
        WorldMaps::with_height(height, biome_png, biome_sidecar, table)
    }

    /// As [`WorldMaps::from_parts`], for a height map already read.
    pub fn with_height(
        height: HeightMap,
        biome_png: &[u8],
        biome_sidecar: &str,
        table: &str,
    ) -> Result<WorldMaps, MapError> {
        let table = BiomeTable::from_text(table)?;
        let biome = BiomeMap::from_png(biome_png, biome_sidecar, &table)?;
        if height.grid != biome.grid {
            return Err(MapError::GridsDiffer {
                height: height.grid,
                biome: biome.grid,
            });
        }
        Ok(WorldMaps {
            height,
            biome,
            table,
            overlay: None,
            edits: TerrainEdits::new(),
            water: Water::default(),
            streams: Streams::default(),
            landforms: Landforms::default(),
        })
    }

    /// These maps with the overlay map in the bytes of `png`, or with none.
    pub fn with_overlay(mut self, png: Option<&[u8]>) -> Result<WorldMaps, MapError> {
        self.overlay = png
            .map(|bytes| OverlayMap::from_png(bytes, self.biome.grid, &self.table))
            .transpose()?;
        Ok(self)
    }

    /// These maps with `edits` on the ground they generate. The edits must
    /// have been read against these maps' biome table.
    pub fn with_edits(mut self, edits: TerrainEdits) -> WorldMaps {
        self.edits = edits;
        self
    }

    /// These maps with the rivers and lakes of a world file on them.
    pub fn with_water(mut self, water: &WaterData) -> WorldMaps {
        self.lay_water(Water::of(water));
        self
    }

    /// Puts other rivers and lakes on the ground.
    pub fn lay_water(&mut self, water: Water) {
        self.water = water;
        // Streams end where they meet a river drawn by hand.
        self.streams = self.streams.afresh();
    }

    /// These maps with the water of a world file, and with streams that keep
    /// off its towns and cross its roads as seldom as they can.
    pub fn with_world(mut self, file: &WorldFile) -> WorldMaps {
        self.streams = self.streams.keeping(KeepClear::of(file));
        self.with_water(&file.water)
    }

    /// These maps with the streams in the bytes of [`STREAMS_FILE`], or with
    /// none.
    pub fn with_streams(mut self, bytes: Option<&[u8]>) -> Result<WorldMaps, MapError> {
        self.streams = bytes
            .map(|bytes| Streams::from_bytes(bytes, self.height.grid))
            .transpose()?
            .unwrap_or_default();
        Ok(self)
    }

    /// These maps with the gorges and buttes of a landforms file on them, or
    /// with none.
    pub fn with_landforms(mut self, text: Option<&str>) -> Result<WorldMaps, MapError> {
        self.landforms = text
            .map(Landforms::from_text)
            .transpose()
            .map_err(|message| MapError::BadLandforms { message })?
            .unwrap_or_default();
        Ok(self)
    }

    /// True when a cell is in a river, a lake, a stream or a pond, and not
    /// only the sea. `least` is as for [`Water::wet`].
    pub fn wet(&self, cell: WorldCell, least: i32) -> bool {
        self.water.wet(cell, least) || self.streams.wet(cell, least, self)
    }

    /// The ground's height at a cell, in sixteenths of a step, with the water
    /// and its banks: `natural` where there is none near. `laid_back` is how
    /// many cells from the water higher ground is let down to it: [`BANK`],
    /// or a few where cliffs stand by the river.
    ///
    /// [`BANK`]: crate::water::BANK
    pub(crate) fn shape_water(&self, cell: WorldCell, natural: i64, least: i32, laid_back: i32) -> i64 {
        let mut banks = Banks::new(laid_back);
        self.water.bank(cell, least, &mut banks);
        self.streams.bank(cell, least, self, &mut banks);
        banks.shape(natural)
    }

    /// Reads the five files of a maps folder, such as `data/world/maps`, and
    /// its overlay map, landforms and streams if it has them.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(dir: &std::path::Path) -> Result<WorldMaps, MapError> {
        let maps = WorldMaps::read_bare(dir)?;
        let path = dir.join(STREAMS_FILE);
        let png = (path.exists().then(|| std::fs::read(path)).transpose()).map_err(|e| {
            MapError::Io {
                file: STREAMS_FILE.to_string(),
                message: e.to_string(),
            }
        })?;
        maps.with_streams(png.as_deref())
    }

    /// Reads a maps folder without its streams, to work them out anew.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_bare(dir: &std::path::Path) -> Result<WorldMaps, MapError> {
        let bytes = |name: &str| {
            std::fs::read(dir.join(name)).map_err(|e| MapError::Io {
                file: name.to_string(),
                message: e.to_string(),
            })
        };
        let text = |name: &str| {
            bytes(name).and_then(|b| {
                String::from_utf8(b).map_err(|e| MapError::Io {
                    file: name.to_string(),
                    message: e.to_string(),
                })
            })
        };
        let maybe = |name: &str| match dir.join(name).exists() {
            true => bytes(name).map(Some),
            false => Ok(None),
        };
        WorldMaps::from_parts(
            &bytes(HEIGHT_PNG)?,
            &text(HEIGHT_SIDECAR)?,
            &bytes(BIOME_PNG)?,
            &text(BIOME_SIDECAR)?,
            &text(BIOME_TABLE)?,
        )?
        .with_overlay(maybe(OVERLAY_PNG)?.as_deref())?
        .with_landforms(
            match dir.join(LANDFORMS).exists() {
                true => Some(text(LANDFORMS)?),
                false => None,
            }
            .as_deref(),
        )
    }

    /// The key of the biome at a world cell, or `None` for sea, unpainted
    /// land or a cell the maps do not cover.
    pub fn biome_at(&self, cell: WorldCell) -> Option<&str> {
        let (x, y) = self.biome.grid.pixel_of(cell)?;
        let index = self.biome.biome(x, y)?;
        Some(self.table.biomes[index].key.as_str())
    }

    /// The painted height at a world cell's map pixel, in metres above sea
    /// level, or `None` outside the maps. No blending between pixels: the
    /// chunk generator's [`crate::chunk::ground_height`] blends them.
    pub fn metres_at(&self, cell: WorldCell) -> Option<i32> {
        let (x, y) = self.height.grid.pixel_of(cell)?;
        Some(self.height.metres(x, y))
    }
}

/// A decoded PNG, before it is checked as a height or biome map.
struct Image {
    width: u32,
    height: u32,
    colour: png::ColorType,
    depth: png::BitDepth,
    palette: Option<Vec<u8>>,
    line_size: usize,
    data: Vec<u8>,
}

impl Image {
    fn describe(&self) -> String {
        let colour = match self.colour {
            png::ColorType::Grayscale => "greyscale",
            png::ColorType::Rgb => "RGB",
            png::ColorType::Indexed => "indexed colour",
            png::ColorType::GrayscaleAlpha => "greyscale with alpha",
            png::ColorType::Rgba => "RGBA",
        };
        let bits = match self.depth {
            png::BitDepth::One => 1,
            png::BitDepth::Two => 2,
            png::BitDepth::Four => 4,
            png::BitDepth::Eight => 8,
            png::BitDepth::Sixteen => 16,
        };
        format!("{bits}-bit {colour}")
    }

    fn rows(&self) -> impl Iterator<Item = &[u8]> {
        self.data.chunks(self.line_size).take(self.height as usize)
    }
}

/// The width, height and values of a 16-bit greyscale PNG.
fn grey16(png_bytes: &[u8]) -> Result<(u32, u32, Vec<u16>), MapError> {
    let image = decode(HEIGHT_PNG, png_bytes)?;
    if image.colour != png::ColorType::Grayscale || image.depth != png::BitDepth::Sixteen {
        return Err(MapError::NotGrey16 {
            file: HEIGHT_PNG.to_string(),
            found: image.describe(),
        });
    }
    let mut grey = Vec::with_capacity(image.width as usize * image.height as usize);
    for row in image.rows() {
        grey.extend(
            row.as_chunks::<2>()
                .0
                .iter()
                .take(image.width as usize)
                .map(|pair| u16::from_be_bytes(*pair)),
        );
    }
    Ok((image.width, image.height, grey))
}

fn decode(file: &str, bytes: &[u8]) -> Result<Image, MapError> {
    let error = |e: png::DecodingError| MapError::Png {
        file: file.to_string(),
        message: e.to_string(),
    };
    let limits = png::Limits {
        bytes: MAX_IMAGE_BYTES,
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().map_err(error)?;
    let info = reader.info();
    let (width, height, colour, depth) = (info.width, info.height, info.color_type, info.bit_depth);
    let palette = info.palette.as_ref().map(|p| p.to_vec());
    let size = reader.output_buffer_size().ok_or_else(|| MapError::Png {
        file: file.to_string(),
        message: "the image is too large".to_string(),
    })?;
    let mut data = vec![0; size];
    let frame = reader.next_frame(&mut data).map_err(error)?;
    Ok(Image {
        width,
        height,
        colour,
        depth,
        palette,
        line_size: frame.line_size,
        data,
    })
}

/// Each pixel of an indexed-colour `image` as the place of its colour in
/// `colours`. A pixel's raw palette index means nothing, since an image
/// editor may reorder the palette. A stray colour is an error only where used.
fn indexed_cells(file: &str, image: &Image, colours: &[[u8; 3]]) -> Result<Vec<u8>, MapError> {
    let palette = match (&image.palette, image.colour) {
        (Some(palette), png::ColorType::Indexed) => palette,
        _ => {
            return Err(MapError::NotIndexed {
                file: file.to_string(),
                found: image.describe(),
            })
        }
    };
    let lookup: Vec<Option<u8>> = palette
        .as_chunks::<3>()
        .0
        .iter()
        .map(|rgb| colours.iter().position(|c| c == rgb).map(|i| i as u8))
        .collect();
    let bits = match image.depth {
        png::BitDepth::One => 1,
        png::BitDepth::Two => 2,
        png::BitDepth::Four => 4,
        _ => 8,
    };
    let mut cells = Vec::with_capacity(image.width as usize * image.height as usize);
    for (y, row) in image.rows().enumerate() {
        for x in 0..image.width {
            let index = palette_index(row, x, bits) as usize;
            match lookup.get(index).copied().flatten() {
                Some(cell) => cells.push(cell),
                None => {
                    let rgb = palette
                        .get(index * 3..index * 3 + 3)
                        .map_or([0, 0, 0], |c| [c[0], c[1], c[2]]);
                    return Err(MapError::UnknownColour {
                        file: file.to_string(),
                        colour: colour_text(rgb),
                        x,
                        y: y as u32,
                    });
                }
            }
        }
    }
    Ok(cells)
}

/// The palette index of pixel `x` in a row packed at `bits` bits a pixel,
/// high bits first.
fn palette_index(row: &[u8], x: u32, bits: u32) -> u8 {
    if bits == 8 {
        return row[x as usize];
    }
    let per_byte = 8 / bits;
    let byte = row[(x / per_byte) as usize];
    let shift = 8 - bits * (x % per_byte + 1);
    (byte >> shift) & ((1u8 << bits) - 1)
}

fn encode(
    grid: &MapGrid,
    colour: png::ColorType,
    depth: png::BitDepth,
    palette: Option<Vec<u8>>,
    data: &[u8],
) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, grid.width, grid.height);
        encoder.set_color(colour);
        encoder.set_depth(depth);
        if let Some(palette) = palette {
            encoder.set_palette(palette);
        }
        // fdeflate, not flate2: flate2's output can change with the backend
        // another crate in the build turns on, and these bytes must not.
        encoder.set_deflate_compression(png::DeflateCompression::FdeflateUltraFast);
        encoder.set_filter(png::Filter::Paeth);
        let mut writer = encoder.write_header().expect("writing to memory");
        writer.write_image_data(data).expect("writing to memory");
    }
    out
}
