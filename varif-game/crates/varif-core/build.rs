//! Embeds the fireside talks in `data/camp` for [`varif_core::talks`], as
//! `camp.rs`.
//!
//! With the `bundled` feature, also embeds the people and quest files in
//! `data/people` and `data/quests`, and the terrain edits in
//! `data/world/edits/heights`, for [`varif_core::bundled`].
//!
//! A browser page has no files to read, so every `*.ron` file in those
//! folders is written into `people.rs` or `quests.rs` as one expression, a
//! slice of (key, text) pairs, which the crate uses as the value of a
//! constant. Native builds without the feature read those folders when they
//! start.

use std::path::Path;
use std::{env, fs};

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
    embed_overlay(&maps, &Path::new(&out).join("overlay.rs"));
}

/// Writes `target` as the bytes of the maps folder's `overlay.png`, or as
/// `None` where it has none. Watching the folder covers the file's coming and
/// going.
fn embed_overlay(maps: &Path, target: &Path) {
    println!("cargo:rerun-if-changed={}", maps.display());
    let source = match maps.join("overlay.png").canonicalize() {
        Ok(path) => {
            let text = path.display().to_string();
            let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
            format!("Some(include_bytes!({text:?}))")
        }
        Err(_) => "None".to_string(),
    };
    fs::write(target, source).expect("write the embedded overlay");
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
