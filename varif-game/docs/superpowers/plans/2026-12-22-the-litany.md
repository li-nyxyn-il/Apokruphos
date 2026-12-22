# The litany

Track P, step P2 of the 21 Dec 2026 implementation plan. The design is "Rites
and Wards (Design)" in Notion, approved by Casimir on 21 Dec.

**Done when:** a rite needs the litany, its odds follow the design's table and
are shown, and a Kraiark who knows the litany can teach it to the player.

## What changes

- `data/rites.ron` holds Hesseh's litany, the reversal and the names the litany
  teaches. `rites.rs` reads it and works out the odds.
- A sheet has `litany` and `spirit_names`, both empty by default, so older saves
  and data load as knowing neither.
- `data/factions.ron`: the Ecumenci have a `kraiark` role, held by everyone whose
  background says Kraiark. Drakos and Jonnoj know the litany.
- `Combatant` has `rites` (what the fighter brings) and `mob` (its species, so a
  name can count). `World::fighter_for` makes both kinds of party fighter.
- `PlanError::NoLitany` refuses a rite from someone who does not know it.
- `Action::TeachLitany` and `Event::LitanyTaught`. The offer is made at every hub
  by code, not data, so any Kraiark who learns the litany makes it.
- The fight screen, the sheet editor, the dialogue editor, the dev menu and the
  command-line sheet follow.

## Numbers (PLACEHOLDER)

The odds in `rites.rs`: 40 for the litany, 20 for the name, 20 for Yhlgori,
willpower / 10, 10 for the office, held from 5 to 95. Ecumene on a
sheet counts as Yhlgori until track R takes it out of the data. `RITE_DAMAGE` stays until
P3 replaces it with the two halves.

## Tests

`crates/varif-core/tests/rites.rs`, and changes to `spirits_and_mounts.rs`,
`haunting.rs` and the fight screen's `tests.rs`.
