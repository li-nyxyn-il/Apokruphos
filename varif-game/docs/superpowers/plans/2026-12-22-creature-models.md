# Creature models

Track B, PR B3 of the implementation plan of 21 Dec 2026 (Notion). Spec:
Fauna design page, 6.4 to 6.8. It follows B1, B2 and B4 and is the last of
the track.

**Done when:** every creature in the bubble stands in the 3D view as one
stand-in that moves with it, and none is drawn on the map or in a fight. The
player can start a hunt from the ground.

## What changes

New `varif-bevy/src/render/view3d/mob_model.rs`, after `party_model.rs`:

- An animal is a lying capsule with a ball for a head; a spirit is an
  upright capsule. Size comes from the species' `size`, colour from its
  family.
- `Glide` slides a model to its creature's new cell and turns it that way.
- `draw_mobs` adds a model for each creature, removes those of creatures
  that are gone, and gives each an outline ID of its own from 256 up. A
  fight's capsules use the same IDs, and the two are never drawn at once.

`game/level/mod.rs`: `LevelAction::Hunt` on the H key hunts the nearest
animal in sight through `Bubble::hunt`.

The view only reads the world.

## Differences from the plan

- The H key is an addition: B2 built hunting on the ground, and nothing in
  the game could start it.
- Small game, small hunters and birds are drawn at half size, since `size`
  alone makes a fox as long as a deer.

## Placeholders

The shapes and their measures, the half size of the small families, the
colour of each family, and the 0.6 seconds a model takes to reach its cell.

## Tests

One model per creature, on its cell, with its own outline; models go with
their creatures, on the map and in a fight, and the world is unchanged. A
model slides without jumps and turns the way it goes. Every species' model
stands on the ground. H opens a hunt on a deer in sight and refuses a wraith.
