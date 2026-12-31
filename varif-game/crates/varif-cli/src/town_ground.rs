//! `varif town-ground [data folder]`: puts every town on the world's own
//! ground, and takes the towns' copies of it again.
//!
//! A town is a region of the world ([`StampMode::Ground`]). Its grid keeps a
//! copy of the ground's heights for the rules that read a town without the
//! maps, and a new height map from Blender leaves the copy behind; the editor
//! takes it again when it saves, and this does without the editor. A town
//! that still has heights of its own has them moved into the terrain edits,
//! with the slope round it, so that it looks as it did.

use std::collections::BTreeMap;
use std::path::Path;

use varif_core::{
    edits_file_stem, ground_height, height_base, parse_world_file, read_world_dir, save_world_dir,
    towns_on_ground, ChunkCoord, HeightEdit, StampMode, Stamps, TerrainEdits, WorldCell, WorldFile,
    WorldMaps, EDITS_DIR,
};

pub fn run(args: &[String]) -> i32 {
    let data = args.first().map_or("data", String::as_str);
    match put_on_ground(&Path::new(data).join("world")) {
        Ok(done) => {
            println!("{done}");
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn put_on_ground(dir: &Path) -> Result<String, String> {
    let maps_dir = dir.join("maps");
    let maps = WorldMaps::read(&maps_dir).map_err(|e| format!("world/maps: {e}"))?;
    let edits = TerrainEdits::read(&dir.join(EDITS_DIR), &maps.table)
        .map_err(|e| format!("world/{EDITS_DIR}: {e}"))?;
    let png = std::fs::read(maps_dir.join(varif_core::maps::HEIGHT_PNG))
        .map_err(|e| format!("world/maps: {e}"))?;
    let text = read_world_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let before = parse_world_file(&text).map_err(|e| e.to_string())?;
    let maps = maps.with_edits(edits).with_water(&before.water);

    let (mut after, edits) = settled(&before, &maps, &height_base(&png));
    let maps = maps.with_edits(edits);
    after.towns = towns_on_ground(&after, &maps);

    let mut chunks = 0;
    let folder = dir.join(EDITS_DIR);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for (coord, edits) in maps.edits.chunks() {
        let path = folder.join(format!("{}.ron", edits_file_stem(coord)));
        let text = edits.to_text(coord);
        if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
            continue;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        chunks += 1;
    }
    let written = save_world_dir(dir, &before, &after).map_err(|e| e.to_string())?;
    Ok(match (written.is_empty(), chunks) {
        (true, 0) => "Every town already has the ground as it is.".to_string(),
        _ => {
            format!("Took the ground of the towns again; wrote {chunks} chunk(s) of terrain edits.")
        }
    })
}

/// The world with every town on the world's own ground, and the terrain edits
/// that give the ground the heights the towns had. `base` names the height
/// map the edits are made on.
fn settled(file: &WorldFile, maps: &WorldMaps, base: &str) -> (WorldFile, TerrainEdits) {
    let seed = file.start.seed;
    let stamps = Stamps::of(seed, file, maps);
    let mut file = file.clone();
    let mut edits = maps.edits.clone();
    let mut chunks: BTreeMap<ChunkCoord, BTreeMap<(u8, u8), i16>> = BTreeMap::new();
    for (grid, stamp) in file.towns.iter_mut().zip(&stamps.stamps) {
        if grid.stamp == StampMode::Ground {
            continue;
        }
        let (low, high) = stamp.reserved_bounds();
        for cell in (low.y..=high.y).flat_map(|y| (low.x..=high.x).map(move |x| (x, y))) {
            let cell = WorldCell::new(cell.0, cell.1);
            let change = stamps.height(cell, maps) - ground_height(seed, cell, maps);
            if change != 0 {
                let (x, y) = cell.in_chunk();
                let chunk = chunks.entry(cell.chunk()).or_default();
                chunk.insert((y as u8, x as u8), change);
            }
        }
        grid.base = match grid.stamp {
            StampMode::Terraced => stamp.base,
            _ => stamps.height(stamp.origin, maps),
        };
        grid.stamp = StampMode::Ground;
    }
    for (coord, changes) in chunks {
        let mut chunk = edits.chunk(coord).cloned().unwrap_or_default();
        let mut heights: BTreeMap<(u8, u8), i16> =
            chunk.cells.iter().map(|c| ((c.y, c.x), c.dh)).collect();
        for (at, change) in changes {
            *heights.entry(at).or_default() += change;
        }
        chunk.base = Some(base.to_string());
        chunk.cells = heights
            .into_iter()
            .filter(|(_, dh)| *dh != 0)
            .map(|((y, x), dh)| HeightEdit { x, y, dh })
            .collect();
        edits.set_chunk(coord, chunk);
    }
    (file, edits)
}
