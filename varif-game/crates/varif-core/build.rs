//! Embeds the fireside talks in `data/camp` for [`varif_core::talks`], as
//! `camp.rs`.
//!
//! With the `bundled` feature, also embeds the people and quest files in
//! `data/people` and `data/quests`, and the terrain edits in
//! `data/world/edits/heights`, for [`varif_core::bundled`]. For the web it
//! packs `data/world/maps/height.png` too, for a smaller download.
//!
//! A browser page has no files to read, so every `*.ron` file in those
//! folders is written into `people.rs` or `quests.rs` as one expression, a
//! slice of (key, text) pairs, which the crate uses as the value of a
//! constant. Native builds without the feature read those folders when they
//! start.

use std::io::Cursor;
use std::path::Path;
use std::{env, fs};

#[path = "src/packed_heights.rs"]
mod packed_heights;

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let camp = Path::new(&manifest).join("../../data/camp");
    embed(&camp, &Path::new(&out).join("camp.rs"));
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_BUNDLED");
    if env::var_os("CARGO_FEATURE_BUNDLED").is_none() {
        return;
    }
    for (folder, target) in [
        ("people", "people.rs"),
        ("quests", "quests.rs"),
        ("world/edits/heights", "edits.rs"),
    ] {
        let dir = Path::new(&manifest).join("../../data").join(folder);
        embed(&dir, &Path::new(&out).join(target));
    }
    let maps = Path::new(&manifest).join("../../data/world/maps");
    println!("cargo:rerun-if-changed={}", maps.display());
    let out = Path::new(&out);
    embed_one(
        &maps.join("overlay.png"),
        "include_bytes",
        &out.join("overlay.rs"),
    );
    embed_one(
        &maps.join("landforms.ron"),
        "include_str",
        &out.join("landforms.rs"),
    );
    if env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "wasm32") {
        pack_height(&maps, &out.join("height.packed"));
    }
}

/// Writes `target` as the maps folder's `height.png`, packed, and stops the
/// build unless every height in it reads back as it was.
fn pack_height(maps: &Path, target: &Path) {
    let png = fs::read(maps.join("height.png")).expect("read height.png");
    let limits = png::Limits { bytes: 1 << 30 };
    let mut reader = png::Decoder::new_with_limits(Cursor::new(png), limits)
        .read_info()
        .expect("height.png is a PNG");
    let kind = reader.output_color_type();
    let grey16 = (png::ColorType::Grayscale, png::BitDepth::Sixteen);
    assert_eq!(kind, grey16, "height.png must be 16-bit greyscale");
    let size = reader.output_buffer_size().expect("height.png fits");
    let mut data = vec![0; size];
    let frame = reader.next_frame(&mut data).expect("height.png reads");
    let pairs = data.as_chunks::<2>().0;
    let grey: Vec<u16> = pairs.iter().map(|pair| u16::from_be_bytes(*pair)).collect();

    let packed = packed_heights::pack(frame.width, frame.height, &grey);
    let same = packed_heights::unpack(&packed) == Some((frame.width, frame.height, grey));
    assert!(
        same,
        "the packed height map does not read back as height.png"
    );
    fs::write(target, packed).expect("write the packed height map");
}

/// Writes `target` as a file of the maps folder, put in with the macro
/// `include`, or as `None` where the folder has no such file. Watching the
/// folder covers the file's coming and going.
fn embed_one(file: &Path, include: &str, target: &Path) {
    let source = match file.canonicalize() {
        Ok(path) => {
            let text = path.display().to_string();
            let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
            format!("Some({include}!({text:?}))")
        }
        Err(_) => "None".to_string(),
    };
    fs::write(target, source).expect("write the embedded map file");
}

/// Writes `target` as a slice of (file stem, include_str!) pairs for every
/// `*.ron` file in `dir`. A missing folder gives an empty slice.
fn embed(dir: &Path, target: &Path) {
    // Cargo scans a watched folder for changes to the files inside it, so the
    // folder alone covers added, removed and edited files.
    // Cargo also calls a watched path that does not exist changed on every
    // build, and would compile the game again each time. So for a missing
    // folder, watch the nearest one above it that is there.
    let watched = dir.ancestors().find(|path| path.exists()).unwrap_or(dir);
    println!("cargo:rerun-if-changed={}", watched.display());

    let mut files: Vec<(String, String)> = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("ron") {
                continue;
            }
            let Some(key) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let absolute = path.canonicalize().unwrap_or(path.clone());
            // include_str! takes a Rust string, so write the path as a debug
            // string, which escapes backslashes. The `\\?\` prefix Windows adds
            // to canonical paths is dropped.
            let text = absolute.display().to_string();
            let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_string();
            files.push((key.to_string(), text));
        }
    }
    files.sort();

    let mut source = String::from("&[\n");
    for (key, path) in &files {
        source.push_str(&format!("    ({key:?}, include_str!({path:?})),\n"));
    }
    source.push_str("]\n");
    fs::write(target, source).expect("write the embedded files");
}
