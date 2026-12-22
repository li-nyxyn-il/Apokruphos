# Deeds and level

Track R, step R4 of the 21 Dec 2026 implementation plan, from the levelling
design Casimir approved on 22 Dec.

**Done when:** doing something for the first time is written down for
everyone who was there, a night's sleep turns enough of that into a level,
and fights between people of level 1 to 6 play as they did.

## What changes

- New `deeds.rs`. A deed is a quest ended (a main quest counts twice), a
  temple city reached, a kind of foe come through a fight with, or a kind of
  spirit banished. Each is kept on the sheet, with its day, and counts once.
- `World::apply` and the clock read deeds from the events they return. The
  kind of foe comes from the fight as it ends, since its events do not say
  who was in it.
- `Event::DeedDone` and `Event::LevelTaken`. A deed of the player's is also a
  line in the journal.
- Levels cost 3 deeds each up to 5, then 5 each up to 30, and are taken at
  the end of a night's sleep, in a bed or in camp. Deeds left over carry on.
- `level_bonus` stays at two a level up to 6, then adds one every second
  level.
- The CLI's sheet shows the deeds toward the next level. The editor's level
  field stops at 30.

## Readings (PLACEHOLDER)

- Every number above but the main quest's 2 is a placeholder.
- An animal or spirit is a kind of foe by its species. A person is one by how
  they fight (bandit, guard or brawler), so that fighting every faction in
  turn earns nothing.
- Winning counts for the whole party, those who went down included. In a lost
  fight only those who got off the field came through it.
- An unseen quest that ends is no deed, since it would give the quest away.
- Someone who starts above level 1 has no deeds, and pays only for the next
  step.
- Quests that ended in a save from before this are not counted afterwards.
- The deed for a tongue comes with R2, which gives tongues their levels.

## Tests

`crates/varif-core/tests/deeds.rs`.
