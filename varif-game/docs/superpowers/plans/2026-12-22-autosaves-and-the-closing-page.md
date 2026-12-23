# Autosaves and the closing page (plan track S, step S1)

From Notion "Death and Capture (Design)", section "When the Pylgrym dies".
Until now the player's death had no screen: the game went on with a dead
Pylgrym.

**Done when:** the Pylgrym's death ends the story on a page of its own, and
the player can go back to just before the fight or to the last night's sleep.

## What changes

- `ending.rs`: `World::closing_page` says where the Pylgrym fell, on what
  date, by whom, after how many days on the road, and who stood there.
  `World.fallen` records who struck, and `World.started_on` when the first
  journey began. Both are absent from older saves, which still load.
- A dead Pylgrym refuses every command (`CommandError::PylgrymDead`) except
  the dev menu's, the clock stops, and quests no longer move.
- The 3D game saves itself, to files of its own beside `save.ron`:

| Autosave | File | Made |
| --- | --- | --- |
| Before the fight | `save-before-fight.ron` | The world just before a fight began |
| Last night | `save-last-night.ron` | On waking, unless the night ended in a fight |

- Every save is written to a `.part` file first and then renamed, so a write
  that fails keeps the older file. This covers F5 too.
- `render/closing.rs`: the page, with a button for each save there is and one
  for a new game.
- Shift+F9 loads the newer autosave at any time.
- Dev menu: the player can be killed, which shows the page, and revived.
- CLI: prints the page, and then takes only `load` and `quit`.

## Readings

- The design names the two autosaves. The page also offers the player's own
  save when there is one, and always a new game, so it is never a dead end.
- F5 is refused once the Pylgrym is dead: it would only write over a save
  worth going back to.
- In the browser there are no files, so the two autosaves last until the page
  is closed.
- ASSUMPTION: the words on the page are PLACEHOLDER, and so is its look.

## Left for later

- The tales on the page wait for renown (R6).
- The CLI does not save by itself.

## Tests

`varif-core/tests/ending.rs`, and the tests in `render/closing.rs`.
