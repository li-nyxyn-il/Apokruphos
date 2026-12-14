# Step 41: the view split

[[apokruphos-documents-hub]]

Pixel Vista roadmap step 41, phase R (groundwork), from "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec). It depends on step 40 (native 3D build, PR 131, merged 14 Dec). Casimir said to start it on 14 Dec.

**Done when:** pure moves; every test passes and both views launch.

## Plan

1. **2D views under `render/view2d/`.** `git mv` of `iso.rs`, `people.rs`, `town.rs`, `strategic_view.rs`, `sprite_dx12.rs` and `sprite_material_dx12.wesl`. Inside them only paths change (`super::camera` becomes `crate::render::camera`, and so on). `View2dPlugin` adds `StrategicViewPlugin` and `TownViewPlugin` (which adds `PeoplePlugin`), as `VarifGamePlugins` did.
2. **An empty `render/view3d/`.** `View3dPlugin` adds nothing yet. Step 43 puts the 3D canvas in it.
3. **Chosen at launch.** `varif_bevy::View` (`TwoD`, the default, or `ThreeD`) is a field of `VarifGamePlugins` and a resource in the app. `cargo bevy -- --view 3d` picks the 3D view; a bad name stops with a message. The web build takes the default.
4. **What stays shared in `render/`.** `camera.rs` (the pixel canvas and screen camera; step 43 builds on `CanvasFit`), `hud.rs`, `dialogue.rs`, `fight/` (bevy_ui over whichever view is under it; step 52 adds the 3D overlay) and `strategic.rs` (the parchment map pieces, which the editor reads too).

## Guesses (`ASSUMPTION`)

- The fight screen stays shared for now rather than moving to `view2d/`: it is bevy_ui, not iso drawing, and the roadmap keeps `fight/model.rs`. Its board drawing changes at step 52.
- `hud.rs` still asks `view2d::town::in_a_town` whether the party is in a town. It is world logic, not drawing, and stays where it is until step 63 replaces the town view.
- With the 3D view chosen, the 2D world camera from `camera.rs` still runs and draws nothing; step 43 decides what the 3D view does with it.
- The old plans in `docs/superpowers/plans/` keep the old paths, as records of when they were written.

## Tests

`crates/varif-bevy/src/lib.rs` (3): `--view` names `2d` and `3d` and nothing else, with 2D the default; each view's plugin group has its own view plugin and not the other; both views launch headless out of the title screen into the same mode, and only the 2D one builds its town view. The existing 342 tests pass unchanged apart from their import paths.
