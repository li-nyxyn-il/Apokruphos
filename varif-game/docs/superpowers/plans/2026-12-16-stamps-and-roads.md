# Step 69: stamps and roads in the editor

Pixel Vista 3D roadmap step 69 (old step 39), spec §10. "Terraced or draped
stamps and road polylines, previewed on 3D ground."

**Done when:** Casimir bends a road or changes a town's setting and sees it
on the ground.

## What it adds (`varif-bevy/src/editor/`)

- **Road shapes on the map (`world_map.rs`).** Roads are drawn along their
  shapes, not straight between places, and clicks hit the shape. With a road
  picked (Roads table, Select tool) its inner shape points show as handles:
  - drag a point to bend the road (one undo step a drag); the status gives
    the new drawn length beside the road's own leagues, which a bend does
    not change (`check-data` still warns when they stray);
  - double-click the road to add a point there (a road with no shape gets
    one: its two places and the new point);
  - right-click a point to take it out. The two ends stay on their places.
- **Town stamp setting (`world_town.rs`).** The town grid view has
  Terraced / Draped for how the grid sits on the ground (`TownGrid::stamp`),
  as an undoable edit.
- **3D ground preview (`ground_preview.rs`).** A window with an oblique 3D
  picture of 4 x 4 chunks (128 x 128 cells) of generated ground, with roads,
  town stamps, water and cliffs, turnable a quarter at a time and with a
  height stretch of 1 to 4. It is drawn on the CPU, back to front, so the
  editor needs no 3D pass and the picture can be tested.
  - **World mode** ("3D preview" on the map and town views) builds the ground
    from the world as edited, saved or not, on the world folder's maps and
    terrain edits, around the picked road point, else the picked place's
    town grid, else the picked place. It rebuilds only when the world
    changes.
  - **Terrain mode** ("3D preview" in its panel) shows the middle of its view
    as sculpted, redrawn after each stroke, undo, redo or clear. This is the
    3D preview step 68 left for this step.

The preview is not the game's Pixel Vista look; the game's 3D view
(`--view 3d`) stands on the same generated ground.

## Tests (lean)

- Shape points move, add and go, and the ends stay (one table).
- Dragging a shape point on the map bends the road in one undo step.
- Switching Yhlgrym to draped changes the previewed ground, and the preview
  rebuilds only when the world changes (the step's gate).
- The picture is sized by the ground and turns.

The on-screen check (how it looks and feels) is Casimir's.
