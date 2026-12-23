# Apokruphos application icon — Ecumenci Golden Tree

Casimir approved 23 Dec 2026. Source bundle for the desktop application icon.

| File | Use |
| --- | --- |
| `apokruphos.ico` | Windows multi-resolution 32-bit ICO (16, 24, 32, 48, 64, 128, 256). Embedded into the `varif-bevy` binary on Windows builds via `build.rs`. |
| `apokruphos.icns` | macOS ICNS (16–1024 + Retina), squircle-masked. Ready for `.app` / `cargo-bundle` packaging; the repo has no macOS bundle metadata yet. |
| `png/apokruphos_{16…1024}.png` | Square PNG masters. The Bevy desktop window / taskbar icon embeds `png/apokruphos_256.png` at compile time. |
| `png/apokruphos_macos_1024.png` | Squircle-masked 1024 master used to build the ICNS. |
