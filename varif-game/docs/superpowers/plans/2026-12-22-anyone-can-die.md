# Anyone can die (plan track S, step S2)

From Notion "Death and Capture (Design)", sections "When someone else dies"
and "If Donold dies". Ruling (Casimir, 22 Dec 2026): everyone may be killed,
Donold included. Closing the main story is acceptable, to an extent. Bugs are
not. The one essential person is Felydian.

**Done when:** every person in the data can be killed, at every stage of
every quest, and the party can still talk, travel, camp and save.

## What changes

- `World::die` is the one place anyone but the Pylgrym dies. It keeps the day
  (`Person::died_on`).
- `essential: true` in a person's file marks someone nobody may kill. Only
  Felydian has it. `Command::Kill`, the player's choice of fate and a
  winner's own draw all refuse it, with *"Not here, and not by you."* The
  Kill button is greyed out for him. Saves from before the mark protect him.
- Each quest stage lists who it `needs`, and who it names but can go on
  `without`. When someone needed is dead, the quest takes its own exit for
  that, if it has one, or closes and says why in the journal.
- `check-data` warns, and so with `--strict` refuses, when a stage names
  somebody it does not list, or could be stranded by the deaths of those it
  says it can spare. The editor's Stages tab edits both lists.
- Ten days after the death of a faction's head, the holder of its `heir`
  role follows. With no living heir the seat stands empty. Other offices of
  the dead fall vacant at the same time.
- A companion who dies in the player's company, and not by the player's
  hand, is held against the player by their Line: a crime kind of its own,
  `lost`, that the county does not record.

| PLACEHOLDER | Value |
| --- | --- |
| Days before a death is answered | 10 |
| Weight of a lost companion | 5, against 20 for a murder |
| How fast it fades | half in 60 days, as a murder does |

## Readings

- The page says this about Donold. The smaller grievance applies to any
  companion who belongs to a Line, since the reason is the same.
- `River Market Manifests` gets an ending for Haskel dying after the palace
  has already freed the eleven. Its journal line is PLACEHOLDER.
- A quest closed by a death counts as failed, and is no deed toward a level.
- An unseen quest closes without a word.
- Those who serve someone the player murdered may attack rather than talk.
  That was so already.
- The checks see only the people a stage's topics, objectives and exits name.
  Donold is in no line of dialogue in Tharra's Seal, so he is listed by hand.

## Left for later

- What the dead carried stays with them (S6). A story item on a dead
  companion cannot be reached until then.
- The tale of Donold's death waits for R6, and bringing him home for S6.
- The other companions speaking about a death that night needs written lines.
- Felydian's assassination is not in the game. The dev menu can lift his mark.

## Tests

`tests/anyone_can_die.rs`: the sweeps, and a test for each rule above.
