# Plants by biome

Track N, step N1 of the 21 Dec 2026 implementation plan. The scatter table had
eight generic props for four biomes, and the 3D view drew none of them, so a
boulder was a wall nobody could see. Now each biome grows its canon plants, and
every prop has a placeholder shape.

**Done when:** the same seed gives the same plants, no tree stands on a road, on
water or in a town, and flowers show in spring only.

## What changes

- `data/world/maps/scatter.ron`: eleven trees, three flowers and five low plants
  from Flora (Design) 6.1, on seven biomes. The five biomes with no canon plants
  get nothing.
- `scatter.rs`: a rule may hold to a height band (`from_metres`,
  `below_metres`). Shentzlia is one biome in three bands.
- `bubble/mod.rs`: a party standing in a prop's cell can step out of it. Travel
  across country and old saves know nothing of props, and trees make landing in
  one likelier.
- `view3d/plants.rs` (new): a shape for each prop key, built with the chunk's
  terrain on the same background job, as children of the chunk. Three meshes a
  chunk: always, in bloom, out of bloom. The world's date picks which show.

## Readings (ASSUMPTION)

- The crimson field flower and the tree are one word, koniphyr (Casimir, 16 Dec),
  but two plants on the Flora page. The flower's key is `koniphyr_flower`.
- Zeiphyr grows in Maphlia: Flora 6.1 leaves it out, sections 1 and 2 and the
  Biomes page have it there.
- Left out: saebyl (its mountains are on no biome yet), budding bonnets (no
  canon colour), and crops, orchards and marshes (step N2).
- Merrywood and skhok blossom in spring and are green the rest of the year,
  winter too: canon gives them no winter look.
- PLACEHOLDER: every density, band height (1,250 m and 1,600 m), shape, size and
  colour.

## Tests

`crates/varif-core/tests/scatter.rs` and `tests/bubble.rs`, and in
`view3d/plants.rs`. The pinned scatter and roaming-creature numbers change
because trees now block cells. The terrain pins do not.
