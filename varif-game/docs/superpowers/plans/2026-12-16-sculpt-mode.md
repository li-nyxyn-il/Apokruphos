# Step 68, part 2: Terrain mode in the editor

Pixel Vista 3D roadmap step 68 ("Sculpt mode"), spec §10.5, on top of part 1
(the core's `Sculptor`, PR #152) and step 67's terrain edits (PR #151).

Open with `cargo bevy -- --edit data/world` and pick **Terrain** in the mode
switch. Terrain mode needs the editor opened on the world folder, since it
reads `world/maps` and writes `world/edits/heights`.

## What it does (`varif-bevy/src/editor/terrain_mode.rs`)

- **View.** A top-down picture of 8 x 8 chunks (256 x 256 cells, a pixel a
  cell), centred on the first place when it opens. Right-drag pans a chunk at
  a time; "Jump to chunk" and "Jump to place" move it. The pointer shows the
  brush's reach and a tooltip with the cell, its chunk, its height and its
  edit.
- **Overlays.** Relief (height bands lit from the north-west, water, roads
  and stamps tinted), Walkability (ramps yellow, cliffs red, water blue,
  blocked cells black) and Edits (a heat map: raised red, lowered blue,
  painted biome green).
- **Brushes.** Raise, Lower, Smooth, Flatten and Paint biome (with a biome
  list), with radius 0 to 16 cells and hardness 0 to 256. A left drag is one
  stroke and one undo step; a dab lands each time the pointer reaches a new
  cell. Touched chunks and their neighbours are generated again at once, so
  the picture follows the brush.
- **Guard.** Road and town-stamp cells are left alone unless "Edit roads and
  stamps" is ticked (spec §10.5).
- **Undo, Redo, Save.** Save writes each changed chunk's file and removes the
  files of chunks with no edits left; "Save *" shows unsaved edits.
- **Bake** writes the height map with the edits folded in to
  `exports/height_combined.png` beside the data folder (ignored by git). It
  never touches `height.png` or the edits.
- **Clear region** re-reads `world/maps` (after a re-export from Blender),
  marks each edited cell in view green (within one step of the new maps) or
  orange (not), and offers Clear within one step, Clear all, Rebase or
  Cancel. Clearing takes the re-read maps; the undo history starts again,
  since it was made on the old maps.

## Left for later

- The live 3D preview of sculpted ground, and the far terrain refreshing,
  come with step 69 (stamps and roads "previewed on 3D ground").
- Paint material waits until the core has materials.
- The step's gate (edit, bake, Displace in Blender, re-export, clear give
  identical chunks) is proved in the core's test with the bake standing in
  for the re-export. The real round trip through Blender is Casimir's.

## Tests (5, kept lean)

- A stroke saves to a file, the file reads back, and undoing it removes the
  file on the next save.
- The guard keeps road and stamp cells, and lets them go when it is off.
- Bake writes beside the data folder; Clear re-reads the maps and clears.
- A drag on the view (egui frames, no screen) is one stroke.
- The view maps points to cells.
