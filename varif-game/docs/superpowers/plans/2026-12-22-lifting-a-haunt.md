# Lifting a haunt

Track P, step P5 of the 21 Dec 2026 implementation plan. The design is "Rites
and Wards (Design)" in Notion, approved by Casimir on 21 Dec.

**Done when:** a player who is haunted can be rid of it without a fight, by
paying a Kraiark or by a rite in camp, and saves with haunts in them still load.

## What changes

- `Action::LiftHaunt` lifts the oldest haunt, teaches the player the litany and
  spends an evening. `World::offered` adds the choice at every hub of a Kraiark
  who knows the litany, after `Action::Pay` for the silver. The conversation
  then ends, because hours have passed.
- `Command::SpeakRite { speaker, spirit }` in camp. `World::camp_rite` gives the
  odds or the refusal, and `World::camp_rites` lists what the party could do, so
  the screen and the command-line game show the odds before anything is rolled.
- One roll for each spirit and night, from `rng::derive` in its own domain. A
  second speaker would get the same roll, and `Haunt::rite_night` refuses them.
  Nights run from noon to noon, so waiting past midnight is not a new try.
- A mistake marks only that haunt as come back, then opens the one fight that
  `haunt_attack` always opened.
- `Command::LiftHaunt` stays for the dev menu.

## Numbers

From the design: 1 silver, 20 worse over yourself, up to 100 outside a fight.
PLACEHOLDER: the evening is 3 hours.

## Tests

`crates/varif-core/tests/lifting_haunts.rs`, and the camp button in
`crates/varif-bevy/src/render/hud.rs`.
