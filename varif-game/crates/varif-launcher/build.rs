//! Build script for `varif-launcher`: on Windows, embeds the Ecumenci Golden
//! Tree `.ico` and application metadata into the executable.

use std::env;
use std::path::Path;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let icon = Path::new(&manifest).join("../../../varif-art/app-icon/apokruphos.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(icon.to_str().expect("icon path is UTF-8"));
    resource.set("ProductName", "Apokruphos Launcher");
    resource.set("FileDescription", "Apokruphos Hub — Game, Editor & CLI");
    if let Err(error) = resource.compile() {
        panic!("Could not embed {}: {error}", icon.display());
    }
}
