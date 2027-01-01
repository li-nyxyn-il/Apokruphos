# Apokruphos application icon — Ecumenci Golden Tree

Casimir approved 23 Dec 2026. Source bundle for the desktop application icon.

| File | Use |
| --- | --- |
| `apokruphos_tree.svg` | Reusable vector SVG of the Golden Tree (transparent background, `viewBox="0 0 1024 1024"`, single gold-leaf gradient) used to generate the icon masters. |
| `apokruphos.ico` | Windows multi-resolution 32-bit ICO (16, 24, 32, 48, 64, 128, 256). Embedded into the `varif-bevy` and `varif-launcher` binaries on Windows builds via `build.rs`. |
| `apokruphos.icns` | macOS ICNS (16–1024 + Retina), squircle-masked. Ready for `.app` / `cargo-bundle` packaging; the repo has no macOS bundle metadata yet. |
| `png/apokruphos_{16…1024}.png` | Square PNG masters. Both `varif-bevy` and `varif-launcher` embed `png/apokruphos_256.png` at compile time for the desktop window / taskbar icon. |
| `png/apokruphos_macos_1024.png` | Squircle-masked 1024 master used to build the ICNS. |
