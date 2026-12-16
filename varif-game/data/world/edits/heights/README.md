# Terrain edits

Hand-made corrections to the generated ground (Pixel Vista roadmap step 67,
engine spec §10.4). Each edited chunk has one file here, named
`<cx>_<cy>.ron` after the chunk it edits:

```ron
(
    format: 1,
    chunk: (cx: 2040, cy: 1873),
    base: "sha256:…",                                   // optional
    cells: [(x: 4, y: 7, dh: 3), (x: 5, y: 7, dh: 2)],  // sorted by (y, x)
    biome: [(x: 4, y: 7, biome: "upper_shentz")],       // by biome table key
)
```

- `dh` is added to whatever the maps generate at that cell, in whole height
  steps, so a re-exported `height.png` never wipes an edit. It is never 0.
- `x` and `y` are the cell inside the chunk, 0 to 31. Each list is sorted
  by `(y, x)` with at most one entry a cell.
- `biome` paints a cell's biome by its key in `maps/biome_table.ron`.
- `base` records the `height.png` the edit was made against
  (`sha256:` and its hex digest). It changes nothing; `check-data` warns when
  it no longer matches the map.
- Edits are world data, never part of a save game.

With no `.ron` files here the ground is exactly what the maps generate.
`varif-cli check-data` reads this folder, and the Bevy game builds the files
in (the core's `bundled` feature). The editor's Terrain mode
(`cargo bevy -- --edit data/world`) writes them when you save.
