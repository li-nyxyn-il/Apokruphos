# Step 63: towns as stand-in blocks

Pixel Vista 3D roadmap step 63 ("Towns"), with stand-in shapes as Casimir
asked (16 Dec): boxes extruded from the stamp footprints until the CC0
building kit.

**Done when:** Sthepenhall and Yhlgrym stand on the generated ground with
every site reachable.

## What changes

- `varif-core/src/stamp.rs`: `Stamp` keeps the town kit's house lot of each
  cell (`with_lots`, `house_lot`) and answers `walkable_at`. Chunk
  generation doesn't read the lots, so no golden test changes.
- New `varif-bevy/src/render/view3d/town_kit.rs`: `add_town_blocks` adds a
  block over every blocked footprint cell to that chunk's own terrain mesh,
  from the same cell heights:
  - a house lot becomes one house, sandstone walls and a "Bronze Dark"
    roof, one or two storeys of 3.2 m by a draw from town and lot;
  - a blocked cell painted by hand (walls, anything not a lot) becomes an
    ashlar block 4 m high.
  Sides drop to the lower ground next door, or stop at the same block's own
  top, so a block has no inside faces. Houses take an object surface id
  each, so the outline pass draws their edges apart. All numbers and
  colours are PLACEHOLDER.
- `ground.rs`: the chunk meshing task calls it after `mesh_chunk`, so the
  blocks stream, follow the floating origin and outline with the ground.

Open cells stay open, so every site stays reachable as the loader's town
check already makes sure. Today's two towns have no lots (their layouts are
placeholders), so they show walls only; house lots appear once real layouts
mark lots.

## Tests

- Core (`tests/town_fill.rs`): the stamp's house lots are the town kit's.
- Bevy (`town_kit.rs`): in the chunk at Sthepenhall's middle, every blocked
  footprint cell has a top above its ground and no open cell has one.
