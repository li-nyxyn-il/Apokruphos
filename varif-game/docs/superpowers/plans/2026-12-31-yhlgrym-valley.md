# A green Yhlgrym valley, groves, and grass that sways

Casimir, 31 Dec 2026, notes on a playtest from Yhlgrym to Atzhaim:

- The Yhlgrym valley is "its own little microbiome", "a little mountain valley
  oasis in between two deserts", and needs a biome of its own.
- The scene is the manuscript's early spring: "fields of konyphyrs buried
  beneath the swell of their crimson bloom, groves of merrywood and skhok trees
  budding in yellows and pinks", "grass never so green".
- "clusters and groves as oppesed to the even spread we have currently".
- "the ground is not at all green", and grass needs volume: "a lightweight
  particle render or something for swaying grass".
- Shentzlia: "taller trees, denser forest regions along the base of the
  mountains", and less of "the variation is so even".

The shape of the ground is not touched here. Water, animals and leaguestones are
other pieces of work.

## The valley (`biome.png`, `biome_table.ron`)

- `yhlgrym_valley` is the low ground joined to Yhlgrym, painted by
  `varif-art/tools/world_map/valley_biome.py`. Pixels of the mountain belt stay
  the belt's, because that biome raises the ground.
- Encounters, birds, music and talk treat it as open country like the gorge it
  was cut from.

## Why the ground was not green (`terrain_textures.ron`)

Past 45 m the ground is mostly its biome's colour on the map, and the gorge's is
a lake blue. That was laid over the texture, so the valley went blue-grey.
`biome_grounds` now gives a biome a ground colour apart from its map colour.
Five ground textures are new, made from the ones we have in the palette's own
colours by `varif-art/tools/ground_textures.py`.

## Groves and drifts (`scatter.ron`, `varif-core/src/scatter.rs`)

- A rule may keep to `patches` of a smooth noise over the world. Rules that name
  the same noise share its patches, so trees make groves together, bushes ring
  them and flowers lie in drifts.
- It is whole-number arithmetic from the world's seed, so the rules and the view
  see the same trees, on every machine.
- The largest patches are over a kilometre wide: one stretch of Shentzlia is
  sagebrush, the next is open grass.

## Trees (`view3d/plants.rs`)

- The koniphyr is about 36 m, and trees of one kind differ more in size.
- The koniphyr has its crimson bloom, on the lower part of each tier.
- The valley blooms from 1 Zeiphe, a month before the rest. The game begins in
  winter, and the valley is sheltered and watered. A reading to confirm.

## Grass (`view3d/meadow.rs`, `greenery.ron`)

- Blades in meshes of 16 m tiles round the camera, bent by the graphics card
  with the hour's wind. Nothing is built again as they move.
- Out to 60 m (a setting: off, 20 m, 40 m, 60 m). Each blade has its own
  distance to go at, and sinks into the ground before it does, so there is no
  edge.
- A blade is never thinner than about a canvas pixel, and turns its flat side to
  the eye. Both are there to keep it from flickering.
- The depth, colour and surface ID passes bend it with the same lines
  (`sway.wesl`).
- No rule knows the grass.
