//! `varif survey-water [--data <folder>]`: works out where the world's
//! streams, rivers and ponds run from the height map, and writes them to
//! `world/maps/streams.bin` ([`varif_core::drainage`]).
//!
//! Run it again whenever the height map changes: until then `check-data`
//! warns. Run it, too, after drawing a big river or lake in the editor's
//! World view, for streams to run to it from all around. It takes about half
//! a minute in a release build, and some minutes without `--release`.

use std::path::Path;

use varif_core::{
    parse_world_file, read_world_dir, survey_base, survey_water, Found, StrategicImage,
    WorldMaps, STREAMS_FILE,
};

use crate::road_shapes::STRATEGIC_IMAGE;

fn survey(dir: &Path) -> Result<Found, String> {
    let world_dir = dir.join("world");
    let maps_dir = world_dir.join("maps");
    let text = read_world_dir(&world_dir).map_err(|e| format!("world: {e}"))?;
    let file = parse_world_file(&text).map_err(|e| format!("world: {e}"))?;
    let maps = WorldMaps::read_bare(&maps_dir).map_err(|e| format!("world/maps: {e}"))?;
    let base = survey_base(&maps_dir).map_err(|e| format!("world/maps: {e}"))?;
    let path = dir.join(STRATEGIC_IMAGE);
    let at = |e: String| format!("{}: {e}", path.display());
    let bytes = std::fs::read(&path).map_err(|e| at(e.to_string()))?;
    let image = StrategicImage::from_png(&bytes).map_err(at)?;
    let (png, found) = survey_water(&file, maps, &base, |cell| image.water(cell));
    let path = maps_dir.join(STREAMS_FILE);
    std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(found)
}

/// Runs `survey-water` with the arguments after it.
pub fn run(args: &[String]) -> i32 {
    let dir = match args {
        [] => "data",
        [flag, dir] if flag == "--data" => dir,
        _ => {
            eprintln!("survey-water takes only --data <folder>");
            return 2;
        }
    };
    match survey(Path::new(dir)) {
        Ok(found) => {
            println!(
                "Wrote world/maps/{STREAMS_FILE}: streams through {} of the height map's pixels, \
                 {} of them rivers over 30 m wide; {} ponds and lakes, {} of them with no way \
                 out; {} hollows that should hold a lake have none.",
                found.streams, found.rivers, found.ponds, found.closed, found.leaks
            );
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}
