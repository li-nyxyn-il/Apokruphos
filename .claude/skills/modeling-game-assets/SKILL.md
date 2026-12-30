---
name: modeling-game-assets
description: Use when modelling, texturing, revising or exporting a 3D asset for Apokruphos in Blender (weapons, armour, metal objects, props, buildings, characters, plants, animals), when a .glb looks dull, blurry, patchy or off-palette, or when a model needs a new palette colour.
---

# Modelling game assets

Models are built by a script, painted one texel at a time in palette colours, checked as an exported `.glb`, shown to the user, then imported and looked at in the game.

## Read the category file first

| Asset | File |
|---|---|
| Weapons, armour, anything metal | [references/weapons-and-metal.md](references/weapons-and-metal.md) |
| Buildings, characters, plants, animals | None yet. Use this page, agree scale and triangle budget with the user, then add a file with what was learned |

## The rules

| | |
|---|---|
| Scale | Real metres. A person is 1.8 m, a storey 3.2 m (`varif-game/.../view3d/tactical.rs`, `town_kit.rs`) |
| Axes | z up in Blender, y up in the `.glb`. No leftover move, turn or scale on the object |
| Origin | Where the game holds or places it: middle of the grip, or the ground under it |
| Texels | 80 a metre for held things. Ask for anything much larger |
| Colour | Only colours from the newest `varif-art/style/palette-v*.json`, by name |
| Filtering | Nearest (`Closest`) on every texture |
| Roughness | 0.35 or more: smoother sparkles at 640 x 360 |
| Metallic | 0 or 1, by material, painted in the metal/roughness texture. One object can mix them |
| Files | `varif-art/models/<group>/item_<name>.{py,blend,glb}`, pictures in `preview/` |

## Steps

1. **Look at the references.** The painting decides the form; the icons and the palette ramp decide the colours. Read the ramp's entry in `varif-art/style/style-guide.md`.
2. **Check Blender.** If the user wants it done through the Blender MCP, test the connection and report a failure before anything else. Find out which file is open and whether it has unsaved changes. `varif_world.blend` is the only copy of the world sculpt: never build in it or save over it.
3. **Write the build script** with `scripts/varif_asset.py`. Copy the shape of `varif-art/models/mythic/item_niaviopti.py`. It runs in background Blender, so it cannot disturb the open window:
   `D:/Blender/blender.exe --background --factory-startup --python <script>` (about a minute).
4. **Look at every preview yourself** and fix what is wrong before showing anybody. `_texels.png` shows it at one pixel a texel: the silhouette must still read there.
5. **Check the export:**
   `D:/Blender/blender.exe --background --factory-startup --python <this skill>/scripts/check_glb.py -- <file.glb> --tris <budget>`. Fix every `CHECK FAIL`.
6. **Show the user** front, side and the feature that matters most. The model is finished when they say so. Give the paths of the `.blend` and `.glb`.
7. **Import it**, from the repo root: `python varif-art/tools/import_model.py <key>`, with `--kind HeldItem`, `Prop` or `Building` the first time. It repeats the check, copies the `.glb` to `varif-game/assets/models/` only if it passes, and lists it in `varif-game/data/render/models.ron`. Never copy a `.glb` there by hand.
8. **Look at it in the game**, from `varif-game`: `cargo bevy -- --portrait <key> <folder>` writes pictures by day, at golden hour and at night (about a minute). Look at all three, then show the user. To walk round it: F1, World tab, Models.
9. **Add what was learned** to the category file: what the user corrected, and the fix.

The script stops if the `.blend` was edited by hand. Ask before passing `overwrite_hand_edits=True`.

## New palette colours

Try the existing ramps first. If the user agrees a new colour is needed: at least dE 8 (CIEDE2000) from every other colour, darkest first inside its ramp, in a new `palette-vN.json` (older files stay as they are). Then update `palette.rs`, `Cargo.toml`, `palette_fixture.py` (run it), the palette tests and the style guide's change log. Run `python -m unittest discover varif-art/tools` and `cargo test -p varif-bevy --lib palette`.

## What the game does with it

Palette pixels first, then light, shine and shadow on top, all drawn at 640 x 360; then outlines, sky and haze, glow and colour balance; then the picture is enlarged. So detail smaller than a texel is lost, and a lit colour is not snapped back to the palette.

Shapes built in code take their shine from a `Material` (`painted_as` in `tactical.rs`, numbers in `varif-game/data/render/materials.ron`); a `.glb` carries its own in its metal/roughness texture. Use the same numbers in both.

A model keeps its own colours, shine and glow, and takes the game's light, cloud shadows and outlines (`view3d/models.rs`). Metal mirrors the sky's and the ground's colours at that hour (`mirrored_light` in `surface.wesl`), so it is dark at night away from a lamp. It does not mirror trees, people or other things near it.

Not done yet: models in a character's hand, models placed in the world, animation, and models in the web build. Check whether that has changed, and never tell the user a model was tested in the game unless it was.

## Common mistakes

| Looks like | Fix |
|---|---|
| Camouflage or static | Fewer colours, in runs along the form. No random texels |
| A ladder or row of dots | Do not alternate texels along a long part |
| Neighbour colours at edges | Let `face()` nudge the UVs inwards |
| Colours differ from the palette in renders | View transform `Standard`, not AgX |
