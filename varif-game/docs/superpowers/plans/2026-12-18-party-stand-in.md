# A placeholder model for the party in the 3D view

Casimir asked (18 Dec) for a placeholder model for the player in the 3D
view, as the roadmap already does for fighters (capsules, step 52), until
the CC0 humanoid (step 49).

**Done when:** in `--view 3d`, the third-person camera looks past a shape
standing on the party's feet, which faces the way the party walks, and
which is gone in first person, on the strategy map and in a fight.

## What changes

New `varif-bevy/src/render/view3d/party_model.rs`:

- `PartyModel`: a parent entity with two children on the terrain's surface
  material: a capsule 1.8 m tall, 0.35 m radius, in "Cloak Bright" (as the
  party's fighter capsules), and a small "Skin Light" block at head height
  on its front, so its facing reads. Both carry `SurfaceObjectId(510)`, so
  the outline pass draws one silhouette.
- `place_party_model`, run right after `rig::place_camera`: stands the
  model on the same feet the camera orbits (focus cell, offset in the cell,
  blended ground height), turns it to the way it last moved
  (`walked_heading`, ignoring standing still and jumps over 2 cells), and
  hides it in first person, on the strategy map and while the fight camera
  has the view (`shown`).

Elsewhere:

- `rig.rs`: the feet sum in `place_camera` moves to `feet_height` and
  `feet_position`, shared with the model.
- `tactical.rs`: `swatch` and `painted` become `pub(crate)`.

All sizes and colours are PLACEHOLDER.

## Tests

- `party_model` unit tests: headings for north, east, south and a step
  across a cell edge; no turn standing still or on a jump; the model's
  front faces its heading; shown only in third person, off the map, out of
  a fight.
- `view3d::tests::the_party_stands_in_front_of_the_third_person_camera`:
  after streaming the first leg, the model is on the feet, shown, and in
  front of the camera; in first person it hides.
