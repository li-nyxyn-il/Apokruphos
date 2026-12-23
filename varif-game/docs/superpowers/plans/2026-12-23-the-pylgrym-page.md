# The Pylgrym page (Track R, step R8)

Design: "Levelling (Design)" in the Design Bible, approved 22 Dec 2026.

**Goal:** one page, beside the journal, that says who the Pylgrym has become:
level and skills, tales, standings and tongues. Skill points are spent there.

## What is built

1. `World::pylgrym_page()` in `varif-core/src/pylgrym.rs`: four sections of
   plain rows, so the screen and the command line say the same things.
2. `render/pylgrym.rs` in `varif-bevy`: the page. **Pylgrym** on the button
   bar or **L** opens it, and **L**, **Esc** or **Close** closes it. **Raise**
   beside a skill spends a point.
3. `pylgrym` in the CLI prints the same page.
4. It takes the keys and the pointer while it is open, the real-time clock
   waits, and only one such page is open at a time, as with the journal, the
   packs and the settings.

## Readings

- A tale lists the towns and temple cities it has been heard in, nearest
  first.
- "Raise" is only shown when a point can be spent on that skill.
- The nine are always listed, also those the player has no standing with yet.
  The page does not say whether any of them is listening.

## PLACEHOLDER

The look: plain text in the journal's colours. Also every heading and the
words for an empty section.

## Tests

- `varif-core/tests/pylgrym.rs`: a new Pylgrym's sections, spending, tales,
  standings and tongues.
- `render/pylgrym.rs`: at 360 pixels wide nothing leaves the window or covers
  anything else, a tap spends a point, and it opens and closes in both views.

## Left for later

- No weapon is in the game's data yet, so points in Blade, Spear and Bow do
  nothing until there is one.
