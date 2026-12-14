# Step 40: the native 3D build

[[apokruphos-documents-hub]]

Pixel Vista roadmap step 40, phase R (groundwork), the first step of "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec), from the 3D Pixel-Vista Engine Spec, revision 3.1. D1 makes the game native desktop GPUs only; Casimir chose on 14 Dec to try a WebGPU build for the Pages site (steps 40 and 50). It depends on nothing.

**Done when:** the native build has 3D, today's 2D game and editor run unchanged, and the WebGPU build opens in a desktop browser.

## Plan

1. **Bevy's `3d` feature on.** `varif-bevy` takes Bevy's `2d`, `3d`, `ui`, `png` and `default_font` on every target. `3d` brings `bevy_pbr`, `bevy_gltf`, the tonemapping and SMAA tables, ktx2 and zstd. Audio stays off. Ten crates join `Cargo.lock` (`bevy_gltf`, `gltf` and its parts, `ktx2`, `serde_json` and a few small ones); no version already locked moves.
2. **WebGPU on the web.** The wasm32 build swaps `webgl2` for `webgpu`. Bevy's `2d` set still turns `webgl2` on through `default_platform`, but with `webgpu` on, Bevy 0.20.1 asks the browser for WebGPU only (`WgpuSettings::default` in `bevy_render`'s `settings.rs`) and uses the full limits, not WebGL2's.
3. **A notice for browsers without WebGPU.** `index.html` asks for a WebGPU adapter before the game starts. With none (no `navigator.gpu`, or the browser blocks the graphics card), it hides "Loading" and shows a notice that points to the egui window.
4. **2D stays as it is.** Nothing in `render/`, `game/`, `editor/` or `main.rs` changes. `Camera2d` keeps `Tonemapping::Linear` with or without `3d` (`bevy_core_pipeline`'s `core_2d` registers it), and the sprite shader fix in `sprite_dx12.rs` reads the same on every backend.
5. **wasm32 determinism tests stay required.** The `determinism on wasm32` job is untouched.

## Guesses (`ASSUMPTION`)

- The web build takes `3d` too, so step 50 can try the P0 scene in the browser. It makes the download larger; the `Report the size` step in the Web build shows by how much.
- The notice names Chrome and Edge only, as browsers known to offer WebGPU on the desktop.
- The roadmap says the web build "leaves the required checks". GitHub has no required checks on this repository (its one ruleset only blocks deleting `main` and force pushes), so this PR leaves `web.yml` as it is: the WebGPU build still has to pass like the others. Marking it as not required is Casimir's call.

## Tests

`crates/varif-bevy/src/render/mod.rs` (1): a `Camera3d` takes its perspective projection, and `StandardMaterial` and `bevy::gltf::Gltf` are compiled in. Everything else is the existing suite: `cargo test --workspace`, clippy with `--all-features`, the wasm32 determinism job, and the Web build's `trunk build varif-bevy`, which now compiles the WebGPU build.

Opening the game and editor on screen, and the WebGPU build in a browser, are Casimir's checks: GitHub's runners have no GPU.
