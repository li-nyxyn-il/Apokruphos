//! Terrain edits (Pixel Vista roadmap step 67, spec §10): hand-made
//! corrections to the generated ground, kept for good in the repo.
//!
//! The ground is a pure function of the maps and a seed ([`crate::chunk`]).
//! An edit is a small, sparse layer on top of that function: per chunk, a
//! height change in whole steps for some cells, and a biome for some cells.
//! The generator adds them in ([`crate::chunk::ground_height`]), so the
//! ramps, cliffs and water of an edited chunk, and of the chunks next to it,
//! follow the edited heights, and walking follows them too.
//!
//! - **Where they live.** One file per edited chunk, at
//!   `data/world/edits/heights/<cx>_<cy>.ron` (spec §10.4). The file's name
//!   must match the chunk it names.
//! - **Relative and whole.** A cell's `dh` is added to whatever the maps
//!   generate there, in whole steps, so a re-exported height map from
//!   Blender never wipes an edit (spec §10.2). `base` records which
//!   `height.png` the edit was made against, as `sha256:<hex>`; it is for
//!   people only, and `check-data` warns when it no longer matches.
//! - **Rows, where much is changed.** A chunk with many changed heights has
//!   32 `rows` of 32 characters, `.` for a cell with no change, and otherwise
//!   the change less `lift`, written as a town's heights are
//!   ([`crate::town`]).
//! - **Never in a save.** Edits are world data, like the maps. A save game
//!   holds none of them.
//!
//! With no edits at all, every chunk is exactly what it was before edits
//! existed.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use ron::extensions::Extensions;
use serde::{Deserialize, Serialize};

use crate::maps::BiomeTable;
use crate::space::{ChunkCoord, WorldCell, CHUNK_SIZE};
use crate::town::{char_height, height_char};

/// The version of the edits file format this build writes. It reads 1 too,
/// which had no `rows`.
pub const EDITS_FORMAT: u32 = 2;

/// A chunk with more height changes than this is written as rows of
/// characters, not cell by cell, which would be ten times as long.
const LISTED_CELLS: usize = 64;

/// The mark for an unedited cell in a row.
const NO_EDIT: char = '.';

/// Where the edit files sit under a `world` folder.
pub const EDITS_DIR: &str = "edits/heights";

/// Every terrain edit of a world, by chunk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerrainEdits {
    /// Each chunk's edits are shared, so that a copy for another thread is
    /// cheap however much has been edited.
    chunks: BTreeMap<ChunkCoord, Arc<ChunkEdits>>,
}

/// The edits of one chunk. Both lists are sorted by `(y, x)`, with at most
/// one entry a cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChunkEdits {
    /// The height map the edits were made against, as `sha256:<hex>`, if
    /// known. Informational only: it never changes the ground.
    pub base: Option<String>,
    /// Height changes, in whole steps.
    pub cells: Vec<HeightEdit>,
    /// Biomes painted over the generated ones.
    pub biome: Vec<BiomeEdit>,
}

/// One cell's height change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeightEdit {
    /// The cell inside its chunk, 0 to 31 each way.
    pub x: u8,
    pub y: u8,
    /// Whole steps added to the generated height; never 0.
    pub dh: i16,
}

/// One cell's painted biome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiomeEdit {
    /// The cell inside its chunk, 0 to 31 each way.
    pub x: u8,
    pub y: u8,
    /// The biome's key in the biome table, as the file names it.
    pub key: String,
    /// The biome's place in the biome table the edits were read against.
    pub index: usize,
}

/// A problem with an edits file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditsError {
    /// The file, by name.
    pub file: String,
    pub message: String,
}

impl fmt::Display for EditsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.message)
    }
}

impl std::error::Error for EditsError {}

/// The file as written.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EditsFile {
    format: u32,
    chunk: ChunkKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cells: Vec<CellDelta>,
    /// The height changes of a whole chunk, less `lift`, in place of `cells`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lift: Option<i16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rows: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    biome: Vec<CellBiome>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ChunkKey {
    cx: i32,
    cy: i32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CellDelta {
    x: u8,
    y: u8,
    dh: i16,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CellBiome {
    x: u8,
    y: u8,
    biome: String,
}

/// The file name (without `.ron`) of a chunk's edits: `<cx>_<cy>`.
pub fn edits_file_stem(coord: ChunkCoord) -> String {
    format!("{}_{}", coord.x, coord.y)
}

impl TerrainEdits {
    /// No edits: the ground exactly as the maps generate it.
    pub fn new() -> TerrainEdits {
        TerrainEdits::default()
    }

    /// Reads edits from `(file stem, text)` pairs, such as the files of
    /// `data/world/edits/heights` or [`crate::bundled::edits`], checking
    /// biome keys against `table`.
    pub fn from_files(
        files: &[(String, String)],
        table: &BiomeTable,
    ) -> Result<TerrainEdits, EditsError> {
        let mut edits = TerrainEdits::new();
        for (stem, text) in files {
            let (coord, chunk) = ChunkEdits::parse(stem, text, table)?;
            if edits.chunks.insert(coord, Arc::new(chunk)).is_some() {
                return Err(EditsError {
                    file: format!("{stem}.ron"),
                    message: format!("chunk ({}, {}) is edited twice", coord.x, coord.y),
                });
            }
        }
        Ok(edits)
    }

    /// Reads every `*.ron` file in `dir`, such as
    /// `data/world/edits/heights`. A missing folder is no edits.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(dir: &std::path::Path, table: &BiomeTable) -> Result<TerrainEdits, EditsError> {
        let mut files = Vec::new();
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(TerrainEdits::new()),
            Err(e) => {
                return Err(EditsError {
                    file: dir.display().to_string(),
                    message: e.to_string(),
                })
            }
        };
        for entry in entries {
            let path = entry
                .map_err(|e| EditsError {
                    file: dir.display().to_string(),
                    message: e.to_string(),
                })?
                .path();
            if path.extension().and_then(|e| e.to_str()) != Some("ron") {
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let text = std::fs::read_to_string(&path).map_err(|e| EditsError {
                file: name,
                message: e.to_string(),
            })?;
            files.push((stem.to_string(), text));
        }
        files.sort();
        TerrainEdits::from_files(&files, table)
    }

    /// A short fingerprint of every edit, `fnv1a:` and 16 hex digits, so a
    /// save can tell whether the ground it stood on has been edited since
    /// (roadmap step 70). No edits at all is `none`.
    pub fn digest(&self) -> String {
        if self.chunks.is_empty() {
            return "none".to_string();
        }
        let mut text = String::new();
        for (coord, edits) in &self.chunks {
            text.push_str(&edits.to_text(*coord));
        }
        format!("fnv1a:{:016x}", crate::chunk::fnv1a(text.as_bytes()))
    }

    /// True when there are no edits at all.
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// The edited chunks, in order.
    pub fn chunks(&self) -> impl Iterator<Item = (ChunkCoord, &ChunkEdits)> {
        self.chunks.iter().map(|(c, e)| (*c, &**e))
    }

    /// One chunk's edits, if it has any.
    pub fn chunk(&self, coord: ChunkCoord) -> Option<&ChunkEdits> {
        self.chunks.get(&coord).map(|edits| &**edits)
    }

    /// Sets one chunk's edits, or removes them when `edits` has none.
    pub fn set_chunk(&mut self, coord: ChunkCoord, edits: ChunkEdits) {
        if edits.cells.is_empty() && edits.biome.is_empty() {
            self.chunks.remove(&coord);
        } else {
            self.chunks.insert(coord, Arc::new(edits));
        }
    }

    /// The height change at a world cell, in whole steps (0 where unedited).
    pub fn height_delta(&self, cell: WorldCell) -> i16 {
        if self.chunks.is_empty() {
            return 0;
        }
        let (x, y) = cell.in_chunk();
        self.chunks
            .get(&cell.chunk())
            .and_then(|c| c.height_at(x as u8, y as u8))
            .unwrap_or(0)
    }

    /// The painted biome at a world cell, by its place in the biome table,
    /// if one is painted there.
    pub fn biome(&self, cell: WorldCell) -> Option<usize> {
        if self.chunks.is_empty() {
            return None;
        }
        let (x, y) = cell.in_chunk();
        self.chunks
            .get(&cell.chunk())
            .and_then(|c| c.biome_at(x as u8, y as u8))
    }
}

impl ChunkEdits {
    /// Reads one edits file, named `<stem>.ron`. The stem must be the chunk
    /// the file names, biome keys must be in `table`, and each list must be
    /// sorted by `(y, x)` with at most one entry a cell.
    pub fn parse(
        stem: &str,
        text: &str,
        table: &BiomeTable,
    ) -> Result<(ChunkCoord, ChunkEdits), EditsError> {
        let file = format!("{stem}.ron");
        let fail = |message: String| EditsError {
            file: file.clone(),
            message,
        };
        // `base` is written as a bare string, as in the spec.
        let raw: EditsFile = ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str(text)
            .map_err(|e| fail(e.to_string()))?;
        if !(1..=EDITS_FORMAT).contains(&raw.format) {
            return Err(fail(format!(
                "format {} is not one this build reads (1 to {EDITS_FORMAT})",
                raw.format
            )));
        }
        let coord = ChunkCoord::new(raw.chunk.cx, raw.chunk.cy);
        if stem != edits_file_stem(coord) {
            return Err(fail(format!(
                "names chunk ({}, {}), so it must be called {}.ron",
                coord.x,
                coord.y,
                edits_file_stem(coord)
            )));
        }
        if raw.cells.is_empty() && raw.rows.is_empty() && raw.biome.is_empty() {
            return Err(fail("has no edits; delete the file instead".to_string()));
        }
        let check_cell = |list: &str, x: u8, y: u8, last: Option<(u8, u8)>| {
            if u32::from(x) >= CHUNK_SIZE as u32 || u32::from(y) >= CHUNK_SIZE as u32 {
                return Err(fail(format!(
                    "{list}: cell ({x}, {y}) is outside the chunk (0 to {})",
                    CHUNK_SIZE - 1
                )));
            }
            if last.is_some_and(|(lx, ly)| (ly, lx) >= (y, x)) {
                return Err(fail(format!(
                    "{list}: cell ({x}, {y}) is out of order or repeated; sort by (y, x)"
                )));
            }
            Ok(())
        };
        let mut cells = Vec::with_capacity(raw.cells.len());
        let mut last = None;
        for c in raw.cells {
            check_cell("cells", c.x, c.y, last)?;
            if c.dh == 0 {
                return Err(fail(format!("cells: cell ({}, {}) has dh 0", c.x, c.y)));
            }
            last = Some((c.x, c.y));
            cells.push(HeightEdit {
                x: c.x,
                y: c.y,
                dh: c.dh,
            });
        }
        if !raw.rows.is_empty() {
            if !cells.is_empty() {
                return Err(fail("has both cells and rows".to_string()));
            }
            cells = cells_of_rows(&raw.rows, raw.lift.unwrap_or(0)).map_err(fail)?;
        }
        let mut biome = Vec::with_capacity(raw.biome.len());
        let mut last = None;
        for b in raw.biome {
            check_cell("biome", b.x, b.y, last)?;
            let index = table.find(&b.biome).ok_or_else(|| {
                fail(format!(
                    "biome: cell ({}, {}) names \"{}\", which is not in the biome table",
                    b.x, b.y, b.biome
                ))
            })?;
            last = Some((b.x, b.y));
            biome.push(BiomeEdit {
                x: b.x,
                y: b.y,
                key: b.biome,
                index,
            });
        }
        Ok((
            coord,
            ChunkEdits {
                base: raw.base,
                cells,
                biome,
            },
        ))
    }

    /// The file text of these edits for `coord`, as [`ChunkEdits::parse`]
    /// reads it back.
    pub fn to_text(&self, coord: ChunkCoord) -> String {
        let rows = (self.cells.len() > LISTED_CELLS)
            .then(|| rows_of_cells(&self.cells))
            .flatten();
        let listed = if rows.is_some() { &[][..] } else { &self.cells };
        let (lift, rows) = rows.unzip();
        let file = EditsFile {
            // A file with no rows is as format 1 had it, and stays so.
            format: if rows.is_some() { EDITS_FORMAT } else { 1 },
            chunk: ChunkKey {
                cx: coord.x,
                cy: coord.y,
            },
            base: self.base.clone(),
            lift,
            rows: rows.unwrap_or_default(),
            cells: listed
                .iter()
                .map(|c| CellDelta {
                    x: c.x,
                    y: c.y,
                    dh: c.dh,
                })
                .collect(),
            biome: self
                .biome
                .iter()
                .map(|b| CellBiome {
                    x: b.x,
                    y: b.y,
                    biome: b.key.clone(),
                })
                .collect(),
        };
        let config = ron::ser::PrettyConfig::new()
            .depth_limit(2)
            .extensions(Extensions::IMPLICIT_SOME);
        let text =
            ron::ser::to_string_pretty(&file, config).expect("edits are always writable as RON");
        // The reader turns implicit `Some` on by itself, so the header the
        // writer adds for it is left out.
        let mut out = String::new();
        for line in text.lines().filter(|line| !line.starts_with("#![")) {
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    /// The height change of a cell inside the chunk, if it has one.
    pub fn height_at(&self, x: u8, y: u8) -> Option<i16> {
        self.cells
            .binary_search_by(|c| (c.y, c.x).cmp(&(y, x)))
            .ok()
            .map(|i| self.cells[i].dh)
    }

    /// The painted biome of a cell inside the chunk, if it has one.
    pub fn biome_at(&self, x: u8, y: u8) -> Option<usize> {
        self.biome
            .binary_search_by(|b| (b.y, b.x).cmp(&(y, x)))
            .ok()
            .map(|i| self.biome[i].index)
    }
}

/// The height changes in a file's rows.
fn cells_of_rows(rows: &[String], lift: i16) -> Result<Vec<HeightEdit>, String> {
    let side = CHUNK_SIZE as usize;
    if rows.len() != side {
        return Err(format!("rows: {} of them, not {side}", rows.len()));
    }
    let mut cells = Vec::new();
    for (y, row) in (0..).zip(rows) {
        if row.chars().count() != side {
            return Err(format!("rows: row {y} is not {side} characters long"));
        }
        for (x, mark) in (0..).zip(row.chars()).filter(|(_, mark)| *mark != NO_EDIT) {
            let up = u8::try_from(mark).ok().and_then(char_height);
            let dh = up.and_then(|up| up.checked_add(lift)).unwrap_or(0);
            if dh == 0 {
                return Err(format!(
                    "rows: '{mark}' at ({x}, {y}) is no change of height"
                ));
            }
            cells.push(HeightEdit { x, y, dh });
        }
    }
    Ok(cells)
}

/// The rows of a chunk's height changes and their lift, or `None` where they
/// differ too much for one character each.
fn rows_of_cells(cells: &[HeightEdit]) -> Option<(i16, Vec<String>)> {
    let side = CHUNK_SIZE as usize;
    let lift = cells.iter().map(|cell| cell.dh).min()?;
    let mut rows = vec![vec![NO_EDIT; side]; side];
    for cell in cells {
        let up = cell.dh.checked_sub(lift)?;
        rows[usize::from(cell.y)][usize::from(cell.x)] = height_char(up)?;
    }
    Some((lift, rows.into_iter().map(String::from_iter).collect()))
}

/// The `base` value for a height map: `sha256:` and the lower-case hex
/// SHA-256 of its PNG bytes.
pub fn height_base(png: &[u8]) -> String {
    let digest = sha256(png);
    let mut text = String::with_capacity(7 + 64);
    text.push_str("sha256:");
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// SHA-256 (FIPS 180-4), for [`height_base`]. Whole numbers only.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = bytes.to_vec();
    let bits = (bytes.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_be_bytes());
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(v);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}
