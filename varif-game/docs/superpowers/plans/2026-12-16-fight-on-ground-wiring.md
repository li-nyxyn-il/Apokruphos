# Step 52, part 1: fights begun on the ground are fought there

Pixel Vista 3D roadmap step 52 ("Tactical camera and picking"), built with
stand-in shapes at Casimir's ask (16 Dec). Part 1 puts a fight on the real
ground; part 2 adds the tactical camera, ray-cast picking, capsule fighters
and the grid overlay.

## What changes

- `varif-core/src/combat/scene.rs`: `World::lay_fight_on_ground(&Bubble)`.
  A fight that has played no round and is still on the open field moves onto
  `FightGrid::from_ground`, same size (12 by 9), placed so the party's leader
  stands on the party's cell. Each fighter takes the free walkable cell
  nearest where it would stand: the party by the usual formation; a foe where
  it stands in the bubble when that is on the field, else by the formation.
  Planner posts follow. Nothing moves (returns false) when the leader's cell
  can't be stood on or the field has too few free cells.
  ASSUMPTION: the field faces east, as the open field does.
- `varif-bevy/src/game/level.rs`: `ground_new_fights`, after the clock in
  `GameSet::Command`, lays a fight on the ground when `Event::FightBegan`
  arrives while dropped in.

The CLI never drops in, so its fights and every combat golden are unchanged.

## Tests

- Core (`tests/bubble.rs`): at Yhlgrym's market, a fight begun dropped in
  moves onto the ground: the leader is on the party's cell, one fighter a
  cell, all on walkable cells, it moves only once, and it plays out.
- Bevy (`game/level.rs`): the same through the game: `BeginFight` while
  dropped in gives a fight whose grid has an origin.
