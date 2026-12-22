# Donold's faction, and farewells

Track K, step K1 of the 21 Dec 2026 implementation plan, from Casimir's
answers 14 and 28 of 21 Dec.

**Done when:** a dismissed Donold is with the Audsens only, and someone who
talks through flat lines says a farewell as the player leaves.

## What changes

- `command/party.rs`: someone who followed from the start has nothing set
  aside by joining, so `dismiss` takes the player's faction out of their
  secondary factions. Anyone recruited gets back what they had, as before.
- `npc.rs`: `Bucket::Farewell`. It is never open, so it is never a choice.
- `World::farewell_of` picks the line, and `EndConversation` reports it as a
  `Said` just before `ConversationEnded`.
- The dialogue panel keeps the farewell up for a moment after the talk.
- The editor's "tree from the default" leaves farewells in the file.
- `data/world/dialogue.ron`: one general farewell.

## Readings (ASSUMPTION)

- A person's own farewells come before the general ones.
- Several farewells take turns by the day, with no random draw.
- A farewell whose reply is blank counts as none.
- Someone with a tree of their own says none; their tree ends the talk.

## Placeholders

- The general line, "Farewell, pylgrym."
- `FAREWELL_SECONDS`, 3 seconds on screen.

## Tests

`varif-core`: `tests/dismissal.rs` and `tests/npc.rs`. `varif-bevy`:
`render/dialogue.rs` and `editor/dialogue/tests.rs`.
