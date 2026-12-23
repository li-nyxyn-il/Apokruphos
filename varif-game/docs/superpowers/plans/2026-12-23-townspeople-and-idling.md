# Townspeople in the 3D view, and idling

From Casimir, 23 Dec 2026: simple figures in the 3D view to walk up to and
speak with until his models are ready, and an idling system. "I don't want
anyone just standing in the same spot for hours on end (unless they are a
merchant at a stall for instance)."

**Done when:** the people of a town walk about near where their schedules
have them, in both views, and can be talked to in the 3D view; and a new
idle, for everyone or only for some people in some places, is one new entry
in a data file.

## What changes

- `data/idles.ron` is the pool. An idle has a key, a name, a weight, how far
  from their place people do it, and who does it where: towns, regions, kinds
  of site, factions (with those below them) and heritages. The file explains
  how to add one, with two examples. It holds one idle: loitering, for all.
- `varif_core::idle` works out which idles are open to someone, from where
  they are and who they are, each time they pick one. Every 45 seconds they
  pick, and saunter over to a cell near their place to do it.
- `World::idle_of` says what someone is doing, for animations later. The dev
  menu's People tab shows it.
- `view3d/townsfolk.rs` draws a capsule for each person in a town. **E** talks
  to whoever is named at the foot of the view; a click or tap on them does too.
- The 2D town view shows the same movement.

## Readings

- A merchant stands at the stall while it is open. After hours, and on the
  day of rest, they loiter like anyone else.
- While the turn-based clock waits for an order, people go on idling in real
  time and the hour stands still. Without that nobody would move until the
  player did.
- The minutes that a step on the ground takes do not move other people. They
  would otherwise hurry whenever the player walked.
- Whoever the player is talking to stands still and faces them.
- Someone whose place is within reach can be talked to even when they have
  wandered a little farther off, as before. In the 3D view they must be
  within reach themselves.
- Travellers on the roads are not drawn yet: they cover 40 cells a minute and
  cannot be stopped to talk.

| PLACEHOLDER | Value |
| --- | --- |
| How far people loiter from their place | 4 cells (8 metres) |
| How long they keep to one idle | 45 seconds |
| Sauntering | 20 cells a minute, half a walk |
| The figure | the party's capsule, in "Blue Mid" |

## Left for later

- More idles, and animations for them.
- Nobody sleeps yet, so people loiter through the night too.
- A place with no town grid has nowhere to walk about.

## Tests

`tests/idling.rs`: the pool's data; an Ecumenci priest and a Maphlian pilgrim
at a temple; that people stay near, never jump and never stand for long; the
same world however time is cut up; stalls; and talks. `tests/bubble.rs`: the
party's steps. In the game: the figures, the prompt and the key.
