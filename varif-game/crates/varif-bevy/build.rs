//! On Windows, embeds the Ecumenci Golden Tree `.ico` into the `varif-bevy`
//! binary so Explorer and the taskbar show the file icon. Linux and macOS
//! builds skip this entirely (`CARGO_CFG_TARGET_OS` is not `windows`).

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let icon = std::path::Path::new(&manifest).join("../../../varif-art/app-icon/apokruphos.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(icon.to_str().expect("icon path is UTF-8"));
    if let Err(error) = resource.compile() {
        // Fail the Windows build rather than ship a binary without its icon.
        panic!("Could not embed {}: {error}", icon.display());
    }
}
