# Step 24: town grid painter for the rule layers (placeholder art only)

Roadmap step 24. It depends on step 20 (the authoring document) and step 18 (town grids loaded and walked).

**Done when:** Casimir can replace the placeholder Sthepenhall and Yhlgrym grids himself.

**Checkpoint:** height and walkable done, sites next.

## Plan

1. **Core: `towns.ron` joins the files the editor writes.**
   - `TownGrid` gets `notes`, written only when not empty.
   - `world_part_texts` and `save_world_dir` cover `towns.ron`. Each row of each layer, and each site, gets a line of its own.
   - The comments on the two placeholder grids (`PLACEHOLDER. …` and the 745-cells `ASSUMPTION`) move into their notes, as #57 did for places and roads. The file's header stays, with the editor line added.
   - The test that holds the edited files to exactly what the writer writes now covers `towns.ron` too.
2. **Painter logic** (`editor/town_paint.rs`, no egui):
   - `paint(grid, cell, brush)` for the four layers: height 0–7, walkable open or blocked, ramp, and a site's cell;
   - `resize`, which grows the grid flat and open at the east and south edges, and is refused while a site would fall off;
   - `blank_grid` for a place with sites, with its gates down the west edge, every site reachable, and its origin from the map at 745 cells a map pixel (the figure `towns.ron` already uses as an `ASSUMPTION`);
   - `free_cell`, where a new site goes;
   - `unreached`, the open cells no gate reaches.
3. **World doc.**
   - `town_of`, `new_town`, `set_town` and `delete_town`, each an `EditOp::Towns`.
   - A site added to a place that has a grid is put on a free cell in the same undo step, so it does not start out as an error.
4. **Painter view** (`editor/world_town.rs`): a third view in World mode (Form | Map | Town), for the selected place.
   - **Tools:**
     - Height (0–7);
     - Walkable (open or blocked);
     - Ramp (on or off);
     - Sites (pick a site, then click its cell).
   - Click or drag to paint. One stroke is one undo step.
   - The cells are shaded by height. Blocked cells are crossed out, ramps are hatched, and an open cell no gate reaches is outlined in red. Sites are drawn as labelled dots.
   - Resize (width × depth), Delete grid, and the grid's notes.
   - The place form gets "Paint the town grid", or "Make a town grid" when the place has sites but no grid.
5. **Tests:**
   - the painter logic;
   - a blank grid passes the loader's checks;
   - the document's town edits, and a new site placed on the grid;
   - headless painting: a drag is one undo step, and a click places a site;
   - **done when:** Sthepenhall's grid is replaced by a new, resized and painted one, saved to a copy of the data, and loaded with `load_game_world`. The game's grid is the painted one.

## Not in this step

- The town art (Iyve's painter).
- Painting in the isometric view. The painter draws the grid top-down, as the rules see it.
- Editing a grid's origin. It is set from the map when the grid is made, and kept.
