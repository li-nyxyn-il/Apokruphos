# Step 68, part 1: sculpting in the core

Pixel Vista 3D roadmap step 68 ("Sculpt mode"), spec §10.1, §10.2 and §10.5.
Part 1 is the core behind the editor's sculpt mode: brushes, undo, bake and
clear, as pure functions over the terrain edits of step 67. Part 2 is the
editor's sculpt mode itself (the egui screen, the preview, saving files).

**Done when (step 68):** edit, bake, Displace in Blender, re-export and
clear give identical chunks. Part 1 proves that round trip in a test, with
the bake standing in for the re-exported sculpt.

## Design (`varif-core/src/sculpt.rs`)

- **`Sculptor`** owns the maps with their edits, the seed, and the undo and
  redo stacks. `dab` applies one brush dab; `begin_stroke` and `end_stroke`
  fold a stroke's dabs into one undo step.
- **Brushes** (spec §10.5), all in whole steps: Raise and Lower (one step a
  dab), Smooth (one step toward the rounded 3 x 3 mean), Flatten (one step
  toward the height under the stroke's first dab), Paint biome. Paint
  material waits until the core has materials.
- **Radius and falloff.** A dab touches a disc of `radius` cells. `hardness`
  256 is a hard edge; lower values fade the outer ring out with a fixed 4 x 4
  ordered dither, so a soft brush is still whole steps and always touches
  the same cells.
- **Guards.** The caller passes which cells are protected; the editor will
  protect road and stamp cells unless the user allows them (spec §10.5).
- **Undo** is a stack of `Patch { chunk, old, new }`, whole chunk edits, the
  shape Jackdaw's terrain editor uses (spec §10.1).
- **Bake** returns the height map with the edits folded in: each pixel rises
  by the mean of its cells' edits, rounded to whole metres. Unedited pixels
  keep their exact grey value. It never changes the maps or the edits.
- **Clear.** `clear_preview` gives each edited cell's leftover: the edited
  ground under the old maps less the new maps' own ground. `clear` then
  clears the cells within one step (the spec's suggestion), clears all, or
  rebases (keeps each leftover as the new edit, so the edited cells are
  exactly as before on the new maps). Biome edits are kept.

A small edit averages to almost nothing over a map pixel (31 cells across in
the tests, 744 on today's maps), so a bake carries broad fixes into Blender
but not single cells. Rebasing is the way to keep those.

## Tests (`tests/sculpt.rs`, lean)

- Each brush moves a cell one whole step the right way (one table).
- A dab touches its disc; a soft edge dithers the rim the same way every
  time.
- Protected cells are never touched.
- A stroke undoes and redoes as one, across chunks, and records the base.
- Edit, bake, re-export and clear give identical chunks (the step's gate).
- Rebasing keeps edited cells exact where a bake cannot.
- A bake keeps unedited pixels exact.
