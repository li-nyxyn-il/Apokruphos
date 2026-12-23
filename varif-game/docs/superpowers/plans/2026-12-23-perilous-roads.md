# Perilous roads (plan track S, step S9)

From Notion "Death and Capture (Design)", approved by Casimir on 22 Dec 2026.

**Done when:** a new game can be started with perilous roads, on which robbers
and guards may kill the player, and without it they never do.

## What changes

- `World.perilous_roads`, off in every world and save that does not say
  otherwise.
- The last row of character creation chooses it (`PlayerSetup`). It cannot be
  changed later, but for the dev menu's Combat tab.
- When robbers, or guards who want the player, win a fight, Kill joins the
  fates they draw from (`FateRule::on_perilous_roads`). The fate they mean
  stays theirs, 70 times in 100, and the others share the rest.
- A killed player gets the closing page, and the save from before the fight.

## Readings

- Companions are at the same risk, as in the design's table. Felydian is not.
- Guards who want nobody still kill nobody.
- The law takes a wanted player nine times in ten. It has one fate in the
  ordinary game, so its odds of killing are those of a faction with the usual
  four: 10 in 100.

PLACEHOLDER: the words of the two choices.

## Left for later

- The design also lets someone whose kin or lord the player murdered kill
  them in an ordinary game, with "They mean to kill you" shown before the
  first blow. No step of the plan has it yet.

## Tests

`tests/perilous_roads.rs`: off, 10,000 lost fights with robbers and with
guards kill nobody; on, they seldom do; no faction means to kill; old saves
have it off. Choosing it is in `tests/creation.rs` and the creation screen's
own tests.
