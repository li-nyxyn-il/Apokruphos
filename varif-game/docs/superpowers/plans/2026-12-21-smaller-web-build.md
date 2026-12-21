# A smaller web build

Track G1 of the plan of 21 Dec 2026 ("Work That Needs No Input").

**Done when:** the PR gives the sizes before and after, raw and gzipped, and
the web build still starts.

## What changes

- `Cargo.toml` (workspace): a `web` profile that inherits `release`, with fat
  LTO, one codegen unit and `panic = "abort"`. The plan also asked for
  `strip = true`, but wasm-bindgen warns against it: it removes the section
  that says which wasm features are on. `wasm-opt` strips the names anyway.
- `crates/varif-bevy/index.html` and `crates/varif-gui/index.html`: Trunk
  builds with it (`data-cargo-profile="web"`). The egui window now goes
  through `wasm-opt` at `z` too, as the game already did.
- `crates/varif-bevy/Cargo.toml`: the web build names the parts of Bevy it
  uses instead of taking the `2d`, `3d` and `ui` groups whole. The desktop
  build keeps the groups.
- `crates/varif-core/build.rs`: a missing `data/quests/` no longer makes cargo
  compile the game again on every build. Trunk calls cargo twice, so each web
  build compiled the game twice, which fat LTO would have made much slower.
- `.github/workflows/web.yml`: the size report gives the gzipped size too.

## What the web build leaves out

glTF, animation, morph targets, anti-aliasing, gizmos, gamepads, scenes, UI
widgets, the WebGL2 paths and automatic reflection registration. Nothing in
`varif-bevy/src` uses them outside one desktop test.

Kept on purpose although little uses them yet, because the lighting track
(A2, A5) needs them: `bevy_post_process` for bloom, and `tonemapping_luts`
for TonyMcMapface and AgX.

When the game starts to use one of the parts left out (glTF for the step 49
humanoid, say), its feature goes into the web table in
`crates/varif-bevy/Cargo.toml` as well.
