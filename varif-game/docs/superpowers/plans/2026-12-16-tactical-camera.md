# Step 52, part 2: the fight camera and picking on the ground

Pixel Vista 3D roadmap step 52 ("Tactical camera and picking"), with
stand-in shapes as Casimir asked (16 Dec). Part 1 (PR #166) laid a fight
begun while dropped in on the generated ground.

**Done when:** a fight is planned by clicking cells on generated ground.

## What changes

New `varif-bevy/src/render/view3d/tactical.rs`:

- `TacticalView` resource: heading (four quarters), distance tier (3), grid
  overlay on or off, ease 0 to 1, and the field's middle on the ground.
- `steer_tactical`: eases to the fight view over 0.6 s while a fight on the
  ground is open, and back after. Q and E turn a quarter, the wheel steps
  the distance (14, 20, 28 m), G shows or hides the grid. All PLACEHOLDER.
- `tactical_pose` and `blend_pose`: the rig's `place_camera` blends its
  orbit pose with the fight pose, then snaps as before (§3.2), so a still
  fight camera is pixel-stable.
- `canvas_ray` and `pick_cell`: a tap's canvas pixel (with the guard
  slide) becomes a ray; it is followed a quarter cell at a time until it
  meets a cell's ground. `pick_on_ground` sends that cell to the plan book,
  as a tap on the 2D field does.
- `draw_stand_ins`: a capsule per fighter (party "Cloak Bright", foes
  "Signal Red"), standing, lying down when out, hidden when fled, moved by
  the same beats the 2D field plays; flat tiles over every walkable cell,
  coloured by `CellLook`. PLACEHOLDER until the humanoid (step 49) and 3D
  playback (step 53).

Elsewhere:

- `render/fight`: `Board` carries the grid's `origin`; `cell_look`,
  `planning_marks` and `token_at` are shared by both views. On the ground
  the fight panel shrinks to a bar at the bottom with no background and
  hides its 2D field, so the ground can be clicked.
- `rig.rs`: `steer_rig` leaves the keys and wheel to the fight camera while
  it has the view.

## Tests

- Unit: the fight camera looks at the field from four quarter headings at
  the chosen distance and eases from the rig; a ray through the canvas
  meets the cell under it, a raised cell first, nothing where no ground is
  loaded.
- Game (`game/level.rs`): a fight begun at Yhlgrym's market eases the
  camera to the fight view, and a click on the screen over a free cell
  next to the party plans a move to that cell (the step's gate).
