//! `varif placeholder-maps [maps folder]`: writes rough height and biome maps
//! of the slice route (C2 step 27). The committed maps in `data/world/maps`
//! are Casimir's sculpt; do not run this command on that folder.
//!
//! Everything here is PLACEHOLDER: a few simple shapes, not the real land.
//! The maps cover the rectangle around Sthepenhall, the falls, Yhlgrym and
//! Atzhaim at 2x the strategic map (372 cells a pixel), which keeps the
//! height map near half a megabyte. Running this command writes these
//! shapes over whatever `height.png` and `biome.png` are in the folder.
//!
//! The shapes, in strategic-map pixels and metres above sea level:
//! - the land rises from about 420 m by Sthepenhall to about 1,900 m of
//!   highland toward Atzhaim;
//! - Sthepenhall stands on a plain at 380 m, and Atzhaim's valley floor (the
//!   Atzh'shentzlia) is a basin at 1,450 m;
//! - the river runs from Sthepenhall's plain up an open valley to the foot
//!   of the falls (380 m to 560 m), and the canyon of the Yhl climbs from the
//!   top of the falls (640 m) past Yhlgrym (760 m) to the valley's edge
//!   (1,430 m), its walls rising 120 m a strategic pixel to the land;
//! - Atzhaim's butte stands 170 m over its valley floor.
//!
//! Only whole numbers are used, so the files come out byte for byte the same
//! on every run and every machine.

use std::path::Path;
use varif_core::maps::{BIOME_PNG, BIOME_SIDECAR, BIOME_TABLE, HEIGHT_PNG, HEIGHT_SIDECAR};
use varif_core::{BiomeMap, BiomeTable, HeightMap, MapGrid};

/// The maps' scale: pixels to a strategic-map pixel. The real sculpt is 4x;
/// 2x is plenty for rough shapes and keeps the file small.
pub const SCALE: u32 = 2;
/// The rectangle the maps cover, in strategic-map pixels: left, top, width
/// and height.
pub const AREA: (u32, u32, u32, u32) = (1060, 1000, 380, 360);
/// The height of white in the placeholder height map.
pub const WHITE_METRES: u32 = 8000;

/// Where the slice's places stand on the strategic map (`map_layout.ron`).
pub const STHEPENHALL: (i64, i64) = (1117, 1303);
pub const FALLS: (i64, i64) = (1192, 1205);
pub const YHLGRYM: (i64, i64) = (1226, 1161);
pub const ATZHAIM: (i64, i64) = (1386, 1054);

/// Sub-pixel units: 16 to a strategic-map pixel, so the centre of every 2x
/// (or 4x or 8x) pixel is a whole number of them.
const Q: i64 = 16;

/// Where the canyon of the Yhl meets Atzhaim's valley, a little short of the
/// valley's middle on the line from Yhlgrym.
const VALLEY_EDGE: (i64, i64) = (1352, 1077);

const VALLEY_RADIUS: i64 = 45;
const VALLEY_BLEND: i64 = 25;
const VALLEY_FLOOR: i64 = 1450;
const PLAIN_RADIUS: i64 = 40;
const PLAIN_BLEND: i64 = 30;
const PLAIN_FLOOR: i64 = 380;
const LAND_LOW: i64 = 420;
const LAND_HIGH: i64 = 1900;
const BUTTE_RADIUS: i64 = 3;
const BUTTE_HEIGHT: i64 = 170;
const BUTTE_SLOPE: i64 = 85;

/// A river or canyon: its line, the floor's height at each point, the
/// half-width of its floor and how many metres its walls rise a pixel.
struct Cut {
    points: &'static [(i64, i64)],
    floors: &'static [i64],
    half_width: i64,
    wall: i64,
}

const LOWER_RIVER: Cut = Cut {
    points: &[STHEPENHALL, FALLS],
    floors: &[380, 560],
    half_width: 6,
    wall: 25,
};

const CANYON: Cut = Cut {
    points: &[FALLS, YHLGRYM, VALLEY_EDGE],
    floors: &[640, 760, 1430],
    half_width: 3,
    wall: 120,
};

/// How far the gorge biome reaches either side of the river, in pixels.
const GORGE_REACH: i64 = 11;
/// How far Sthepenhall's piedmont and Atzhaim's valley reach, in pixels.
const PIEDMONT_REACH: i64 = 45;
const VALLEY_REACH: i64 = 70;
/// Along the line from Sthepenhall to Atzhaim, the share (of 1,024) before
/// which the land is Maphlia piedmont and after which it is Shentzlia.
const PIEDMONT_SHARE: i64 = 358;

/// A point in sub-pixel units.
fn q(p: (i64, i64)) -> (i64, i64) {
    (p.0 * Q, p.1 * Q)
}

fn distance(a: (i64, i64), b: (i64, i64)) -> i64 {
    let (dx, dy) = (a.0 - b.0, a.1 - b.1);
    (dx * dx + dy * dy).isqrt()
}

/// How far along the segment a to b the point p's nearest point is, in
/// 1,024ths, and how far p is from it, in sub-pixel units.
fn along(p: (i64, i64), a: (i64, i64), b: (i64, i64)) -> (i64, i64) {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let len2 = vx * vx + vy * vy;
    let dot = (p.0 - a.0) * vx + (p.1 - a.1) * vy;
    let t = (dot * 1024).div_euclid(len2).clamp(0, 1024);
    let near = (a.0 + vx * t / 1024, a.1 + vy * t / 1024);
    (t, distance(p, near))
}

impl Cut {
    /// The distance from p to the cut's line, in sub-pixel units, and the
    /// floor's height at the nearest point.
    fn nearest(&self, p: (i64, i64)) -> (i64, i64) {
        let mut best = (i64::MAX, 0);
        for i in 0..self.points.len() - 1 {
            let (t, d) = along(p, q(self.points[i]), q(self.points[i + 1]));
            if d < best.0 {
                let (lo, hi) = (self.floors[i], self.floors[i + 1]);
                best = (d, lo + (hi - lo) * t / 1024);
            }
        }
        best
    }

    /// The ground the cut leaves at p: its floor, with its walls rising.
    fn ground(&self, p: (i64, i64)) -> i64 {
        let (d, floor) = self.nearest(p);
        let out = (d - self.half_width * Q).max(0);
        floor + out * self.wall / Q
    }
}

/// A basin or plain: flat at `floor` out to `radius`, then blending to the
/// land over `blend` pixels.
fn basin(p: (i64, i64), centre: (i64, i64), radius: i64, blend: i64, floor: i64, land: i64) -> i64 {
    let d = distance(p, q(centre));
    let out = (d - radius * Q).clamp(0, blend * Q);
    floor + (land - floor) * out / (blend * Q)
}

/// The share (of 1,024) of the way from Sthepenhall to Atzhaim that p is at.
fn share(p: (i64, i64)) -> i64 {
    along(p, q(STHEPENHALL), q(ATZHAIM)).0
}

/// The placeholder height at p, in metres.
fn metres(p: (i64, i64)) -> i64 {
    let land = LAND_LOW + (LAND_HIGH - LAND_LOW) * share(p) / 1024;
    let mut h = land;
    h = h.min(basin(
        p,
        STHEPENHALL,
        PLAIN_RADIUS,
        PLAIN_BLEND,
        PLAIN_FLOOR,
        land,
    ));
    h = h.min(basin(
        p,
        ATZHAIM,
        VALLEY_RADIUS,
        VALLEY_BLEND,
        VALLEY_FLOOR,
        land,
    ));
    h = h.min(LOWER_RIVER.ground(p));
    h = h.min(CANYON.ground(p));
    let butte = VALLEY_FLOOR + BUTTE_HEIGHT
        - (distance(p, q(ATZHAIM)) - BUTTE_RADIUS * Q).max(0) * BUTTE_SLOPE / Q;
    h.max(butte)
}

/// The placeholder biome at p, by its key.
fn biome(p: (i64, i64)) -> &'static str {
    if distance(p, q(STHEPENHALL)) <= PIEDMONT_REACH * Q {
        "maphlia_piedmont"
    } else if LOWER_RIVER.nearest(p).0.min(CANYON.nearest(p).0) <= GORGE_REACH * Q {
        "yhlvyn_gorge"
    } else if distance(p, q(ATZHAIM)) <= VALLEY_REACH * Q || share(p) >= PIEDMONT_SHARE {
        "shentzlia"
    } else {
        "maphlia_piedmont"
    }
}

/// The grid both maps are on.
pub fn grid() -> MapGrid {
    let (left, top, width, height) = AREA;
    MapGrid::new(
        HEIGHT_PNG,
        Some(SCALE),
        (left * SCALE, top * SCALE),
        width * SCALE,
        height * SCALE,
    )
    .expect("the placeholder rectangle is inside the world")
}

/// The centre of a map pixel, in sub-pixel units.
fn centre(grid: &MapGrid, x: u32, y: u32) -> (i64, i64) {
    let per = Q / i64::from(grid.scale);
    let at = |pixel: u32, offset: u32| i64::from(pixel + offset) * per + per / 2;
    (at(x, grid.offset.0), at(y, grid.offset.1))
}

/// The two maps.
pub fn maps(table: &BiomeTable) -> (HeightMap, BiomeMap) {
    let grid = grid();
    let mut grey = Vec::with_capacity(grid.width as usize * grid.height as usize);
    let mut biomes = Vec::with_capacity(grey.capacity());
    for y in 0..grid.height {
        for x in 0..grid.width {
            let p = centre(&grid, x, y);
            grey.push(HeightMap::grey_for(0, WHITE_METRES, metres(p) as i32));
            biomes.push(Some(table.find(biome(p)).expect("a biome in the table")));
        }
    }
    (
        HeightMap::new(grid, 0, WHITE_METRES, grey),
        BiomeMap::new(grid, &biomes),
    )
}

const HEADER: &str = "\
// PLACEHOLDER (C2 step 27). Written by `varif placeholder-maps`: rough maps
// of the slice route, Sthepenhall to Atzhaim, from a few simple shapes (see
// crates/varif-cli/src/placeholder.rs). Casimir's Blender sculpt and painted
// biome map replace them. They can be repainted in any image editor, keeping
// the size and the colour kind; running the command again writes the shapes
// back over them.
";

/// The texts of the two sidecars.
pub fn sidecars() -> (String, String) {
    let (left, top, _, _) = AREA;
    let (x, y) = (left * SCALE, top * SCALE);
    let height = format!(
        "{HEADER}//\n// The height map: 16-bit grey, black at sea level, white at {WHITE_METRES} m.\n(\n    scale: Some({SCALE}),\n    offset: ({x}, {y}),\n    sea_level: 0,\n    white_metres: {WHITE_METRES},\n)\n"
    );
    let biome = format!(
        "{HEADER}//\n// The biome map: indexed colour, a biome per colour of {BIOME_TABLE}.\n(\n    scale: Some({SCALE}),\n    offset: ({x}, {y}),\n)\n"
    );
    (height, biome)
}

/// The four files to write, by name.
pub fn files(table: &BiomeTable) -> Vec<(&'static str, Vec<u8>)> {
    let (height, biome) = maps(table);
    let (height_sidecar, biome_sidecar) = sidecars();
    vec![
        (HEIGHT_PNG, height.to_png()),
        (HEIGHT_SIDECAR, height_sidecar.into_bytes()),
        (
            BIOME_PNG,
            biome.to_png(table).expect("the table's colours are good"),
        ),
        (BIOME_SIDECAR, biome_sidecar.into_bytes()),
    ]
}

/// Runs `placeholder-maps` with the arguments after it: the maps folder,
/// `data/world/maps` by default, which must already hold the biome table.
pub fn run(args: &[String]) -> i32 {
    let dir = Path::new(args.first().map_or("data/world/maps", String::as_str));
    let table = match std::fs::read_to_string(dir.join(BIOME_TABLE))
        .map_err(|e| format!("{}: {e}", dir.join(BIOME_TABLE).display()))
        .and_then(|text| BiomeTable::from_text(&text).map_err(|e| e.to_string()))
    {
        Ok(table) => table,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    for (name, bytes) in files(&table) {
        let path = dir.join(name);
        if let Err(error) = std::fs::write(&path, &bytes) {
            eprintln!("{}: {error}", path.display());
            return 1;
        }
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use varif_core::{map_cell_origin, MapCell, WorldMaps};

    fn maps_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/world/maps")
    }

    fn table() -> BiomeTable {
        BiomeTable::from_text(&std::fs::read_to_string(maps_dir().join(BIOME_TABLE)).unwrap())
            .unwrap()
    }

    fn generated() -> WorldMaps {
        let table = table();
        let written = files(&table);
        let bytes = |name: &str| {
            written
                .iter()
                .find(|(file, _)| *file == name)
                .map(|(_, bytes)| bytes.as_slice())
                .unwrap()
        };
        let text = |name: &str| std::str::from_utf8(bytes(name)).unwrap();
        WorldMaps::from_parts(
            bytes(HEIGHT_PNG),
            text(HEIGHT_SIDECAR),
            bytes(BIOME_PNG),
            text(BIOME_SIDECAR),
            &std::fs::read_to_string(maps_dir().join(BIOME_TABLE)).unwrap(),
        )
        .unwrap()
    }

    fn cell_of(place: (i64, i64)) -> varif_core::WorldCell {
        map_cell_origin(MapCell::new(place.0 as i32, place.1 as i32))
    }

    /// The command gives the same bytes every run, and those files pass the
    /// loader's checks on the expected grid. The committed maps are the
    /// sculpt, not these placeholders.
    #[test]
    fn the_command_gives_the_same_bytes_every_run() {
        let maps = generated();
        assert_eq!(maps.height.grid, grid());
        assert_eq!(maps.height.grid.cells_per_pixel(), 372);
        let table = table();
        let first = files(&table);
        assert_eq!(first, files(&table));
    }

    /// Atzhaim stands well above the canyon floor, and the slice places are
    /// in their biomes.
    #[test]
    fn atzhaim_stands_well_above_the_canyon_floor() {
        let maps = generated();
        let atzhaim = maps.metres_at(cell_of(ATZHAIM)).unwrap();
        let yhlgrym = maps.metres_at(cell_of(YHLGRYM)).unwrap();
        let falls = maps.metres_at(cell_of(FALLS)).unwrap();
        assert!(
            atzhaim >= yhlgrym + 500,
            "Atzhaim {atzhaim} m, Yhlgrym {yhlgrym} m"
        );
        assert!(yhlgrym > falls);
        // Yhlgrym is down in the canyon: the rim beside it is far higher.
        let rim = maps
            .metres_at(cell_of((YHLGRYM.0 + 20, YHLGRYM.1 + 20)))
            .unwrap();
        assert!(rim >= yhlgrym + 300, "rim {rim} m, Yhlgrym {yhlgrym} m");
        // Atzhaim's butte stands over its own valley floor.
        let floor = maps
            .metres_at(cell_of((ATZHAIM.0 + 20, ATZHAIM.1)))
            .unwrap();
        assert!(
            atzhaim >= floor + 150,
            "Atzhaim {atzhaim} m, floor {floor} m"
        );
        // The slice places are in their biomes.
        assert_eq!(
            maps.biome_at(cell_of(STHEPENHALL)),
            Some("maphlia_piedmont")
        );
        assert_eq!(maps.biome_at(cell_of(FALLS)), Some("yhlvyn_gorge"));
        assert_eq!(maps.biome_at(cell_of(YHLGRYM)), Some("yhlvyn_gorge"));
        assert_eq!(maps.biome_at(cell_of(ATZHAIM)), Some("shentzlia"));
    }

    #[test]
    fn the_canyon_floor_climbs_from_the_falls_to_atzhaims_valley() {
        let mut last = 0;
        for i in 0..=16 {
            let a = q(YHLGRYM);
            let b = q(VALLEY_EDGE);
            let p = (a.0 + (b.0 - a.0) * i / 16, a.1 + (b.1 - a.1) * i / 16);
            let floor = metres(p);
            assert!(floor >= last, "the canyon floor drops at step {i}");
            last = floor;
        }
    }
}
