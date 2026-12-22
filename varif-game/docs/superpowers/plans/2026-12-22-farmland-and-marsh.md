# Farmland and marsh

Track N, step N2 of the 21 Dec 2026 implementation plan. Farmland and marsh are
overlays on the twelve biomes, not biomes (Casimir, call 25). An optional
`data/world/maps/overlay.png` says where they lie.

**Done when:** without the file the world is identical, and `check-data` refuses
a colour the biome table does not know.

## What changes

- `maps.rs`: `WorldMaps::overlay`, read from `overlay.png` where the folder has
  one. It lies on the biome map's grid, so it has no sidecar and must be of its
  size. `biome_table.ron` gains `overlays`: farmland and marsh, a colour each.
- `chunk.rs`: a chunk knows each cell's overlay. The borders wander with the
  biomes' own. It is not in the chunk's digest: it changes no ground.
- `scatter.rs`: `scatter.ron` gains `overlays`, rules that hold in place of the
  biome's, by the biome underneath. `field_cells` cuts the ground into fields
  that each grow one crop.
- The near ground, the far ground and the strategy map draw an overlay's colour
  in place of its biome's.
- The bundled ground takes `overlay.png` through `build.rs`, since
  `include_bytes!` cannot name a file that may not be there.

No `overlay.png` ships. Where the farms and marshes lie is Casimir's to paint.

## Readings (ASSUMPTION)

- An overlay grows its own plants and none of the biome's wild ones.
- Farmland outside Maphlia and the Ptormyk valley is bare ploughed ground: no
  other biome has a canon crop.
- Marsh has no canon plant, so it grows the plain grasses and bushes.
- An overlay does not touch roaming animals, weather or travel.
- PLACEHOLDER: both ground colours, every density, the 40-cell (80 m) field, and
  the crops' shapes and colours, which are the same all year.

## Tests

`crates/varif-core/tests/overlays.rs`, `crates/varif-cli/src/check.rs`, and the
ground colours in `view3d/terrain.rs`. The pinned digests do not change.
