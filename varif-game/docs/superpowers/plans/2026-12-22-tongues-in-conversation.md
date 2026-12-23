# Tongues in conversation (Track R, step R3)

Design: "Levelling (Design)" in the Design Bible, approved 22 Dec 2026.
Waits on R2 (language levels).

**Goal:** a talk needs a tongue both sides hold at 3, or an interpreter. The
sample Pylgrym notices nothing.

## What is built

1. `interpret.rs`: `World::understanding(person)`, which is `Direct`,
   `Through` an interpreter, `Pointing`, or `Unwritten` for a sheet that names
   no tongue.
2. Without understanding, a conversation opens at a node made on the spot
   (`<pointing>`) with a greeting and, for a merchant, their wares and their
   caravans. No topic, opening, lesson of the litany or lifting of a haunt is
   offered there, and leaving it does not count as talking to someone for a quest
   (`Trigger::TalkedTo`).
3. `text::tongue_note`: why there is little to say, or who interprets. The
   dialogue overlay and the CLI both show it.
4. Conditions `Tongue(cmp)`, the level a talk is held at, for lines written
   for the learned, and `Interpreted(by)`, for a quest that cares who
   overheard. Both are in the dialogue editor.
5. Donold holds Maphlian at 4.
6. The editor's test panes make the player fluent in everything, so any line
   can be tried.

Level setters are already in the dev menu, from R2.

## Why no quest can be shut for good

The first talk of each day teaches, understood or not, so greeting someone
for about a month reaches level 3 in their tongue. The tests lose the
interpreter at every point of every shipped quest and finish it that way.

## Readings

- A talk is held at the lowest level any of its speakers brings to it.
- A tongue of the player's own comes before an interpreter, even a better one.
- An interpreter who is in the party but dead, or is the one spoken to, does
  not count.
- Someone too hostile to talk still starts a fight, whatever they speak.
- Asking someone to join from the travel bar needs no tongue. That is how a
  Pylgrym who shares none finds an interpreter.

## Left for later

No shipped quest has lines for the learned, or minds an interpreter. The
words of the greeting and the note are invented.
