# Fauna: encounter tables by biome

Board card "Fauna: encounter tables by biome and Mob0/Mob1", started by
Casimir on 16 Dec 2026 ("Start the fauna tables"), limited to the Act I
slice: the **Yhl'vyn path** (`yhlvyn_gorge`) and **Shentzlia**, with
PLACEHOLDER weights and stand-in animals. Spec: Fauna design page §6.3
(EncounterTable / EncounterEntry), §8.1, §8.2, §8.10.

Done when: a road encounter meets the animals of the biome the party is
walking through, at that hour, and the same seed still meets the same mobs.

## Stand-in animals

Five new species files in `data/mobs/`, all `road_weight: 0` (they only come
from tables) and marked PLACEHOLDER: coyote, pronghorn, mirasyn, fox, wild
ox. Stats are first guesses from the design page's descriptions.

## Tables

- `data/encounters/<biome>.ron`: an `EncounterTable { biome, entries }`;
  each `EncounterEntry { mob, weight, hours }`. `hours: Some((from, to))`
  limits an animal to a stretch of the day and may wrap past midnight
  (wolves 18 to 6).
- `varif_core::encounter` reads the built-in tables once (`include_str!`,
  so wasm reads them too) and checks each: the biome exists, every mob is a
  known species, and something can be met at every hour.
- `EncounterTable::pick(hour, draw)` picks by weight among the entries about
  at that hour.

## Which biome a road walks through

- `road_biome_profiles(gen)` samples each road's track at 64 even steps and
  reads the biome map there. Front ends hand the result to the world
  (`World::set_road_biomes`), the same way as the map layout: the CLI reads
  the maps from `data/`, the 3D game takes them from its `WorldGround`.
- `World::journey_biome` reads the profile at the share of the road walked,
  either way round.

## Road encounters

- `road_mobs` keeps its draw from the encounter stream, so the stream is
  unchanged. With a table for the journey's biome it picks from that table
  at the world hour; with none (no profile, or a biome without a table) it
  falls back to the old `road_weight` pick, so goldens elsewhere hold.
- Not built yet: off-road encounters use the fallback, and the old 2D view
  (no `WorldGround`) keeps the old encounters until step 72 retires it.

## Tests

`tests/encounters.rs`, two tests: the tables read and check; a road's
profile changes biome along the way, reads the right way round, and a run of
trial days meets only that biome's animals (and at least one new one).
`--test encounters` joins the wasm determinism run.
