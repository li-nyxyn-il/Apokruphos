//! Build script for `varif-bevy`:
//! 1. Embeds the stylized 128×128 terrain textures from `assets/textures/`
//!    (albedo, OpenGL normal, roughness; `_disp_128.png` is source art only and
//!    left out of the binary) so desktop and web builds load the exact same
//!    bytes without needing filesystem access in the browser.
//! 2. On Windows, embeds the Ecumenci Golden Tree `.ico` and the game's name
//!    into the binary.

use std::path::Path;
use std::{env, fs};

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");

    let textures_dir = Path::new(&manifest).join("../../assets/textures");
    embed_terrain_textures(
        &textures_dir,
        &Path::new(&out).join("terrain_textures_embedded.rs"),
    );

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let icon = Path::new(&manifest).join("../../../varif-art/app-icon/apokruphos.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(icon.to_str().expect("icon path is UTF-8"));
    // What Windows calls the program, which is otherwise the crate's name.
    resource.set("ProductName", "Apokruphos");
    resource.set("FileDescription", "Apokruphos");
    if let Err(error) = resource.compile() {
        // Fail the Windows build rather than ship a binary without its icon.
        panic!("Could not embed {}: {error}", icon.display());
    }
}

fn clean_path(path: &Path) -> String {
    let absolute = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = absolute.display().to_string();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

/// Writes `target` as a slice of `(slug, albedo_png, normal_png, roughness_png)`
/// tuples for every texture slug folder under `dir`.
fn embed_terrain_textures(dir: &Path, target: &Path) {
    let watched = dir.ancestors().find(|path| path.exists()).unwrap_or(dir);
    println!("cargo:rerun-if-changed={}", watched.display());

    let mut entries: Vec<(String, String, String, String)> = Vec::new();
    if let Ok(read_dir) = fs::read_dir(dir) {
        for entry in read_dir.flatten() {
            let folder = entry.path();
            if !folder.is_dir() {
                continue;
            }
            let Some(slug) = folder.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let albedo = folder.join(format!("{slug}_albedo_128.png"));
            let normal = folder.join(format!("{slug}_normal_gl_128.png"));
            let roughness = folder.join(format!("{slug}_roughness_128.png"));
            if albedo.is_file() && normal.is_file() && roughness.is_file() {
                println!("cargo:rerun-if-changed={}", folder.display());
                entries.push((
                    slug.to_string(),
                    clean_path(&albedo),
                    clean_path(&normal),
                    clean_path(&roughness),
                ));
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut source = String::from("&[\n");
    for (slug, albedo, normal, roughness) in &entries {
        source.push_str(&format!(
            "    ({slug:?}, include_bytes!({albedo:?}).as_slice(), include_bytes!({normal:?}).as_slice(), include_bytes!({roughness:?}).as_slice()),\n"
        ));
    }
    source.push_str("]\n");
    fs::write(target, source).expect("write embedded terrain textures");
}
