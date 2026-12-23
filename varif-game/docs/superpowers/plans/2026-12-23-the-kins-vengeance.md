# The kin's vengeance (plan track S, after step S9)

From Notion "Death and Capture (Design)", approved by Casimir on 22 Dec 2026:
the row "Someone whose kin or lord you murdered" of "Who does what when they
beat you", which no step of the plan had.

**Done when:** someone whose kin or lord the player murdered may kill the
player when they win, the fight screen says so before the first blow, and the
player can still flee, yield or pay.

## What changes

- `varif_core::vengeance` says who holds a murder against the player
  (`World::murders_held_by`), what they say (`World::kill_warning`) and what
  they would take (`World::kin_price`).
- `DefeatTable::vengeful` is their defeat table, for the player and for
  companions.
- `Command::PayBloodPrice` pays them before the first blow. It is `pay` in the
  command-line game and a button on the fight screen.

| Rule (design) | Value |
| --- | --- |
| What they do when they win | usually Capture; may Kill |
| What they say first | "They mean to kill you." |
| The blood price of a murder | 2 gold, higher by the victim's office |
| The head of a Line | no price; a pardon |

| PLACEHOLDER | Value |
| --- | --- |
| How they choose | 70 in 100 Capture, 15 Kill, 15 Leave |

The words about the blood price are PLACEHOLDER too.

## Readings

- Kin are the members of the victim's Line. A lord is the head of any faction
  the avenger belongs to.
- Yielding always saves the one who yields. Going down does not.
- They take a price only when they opened the fight. Someone the player
  attacks is defending themselves, though they still mean to kill.
- Paying one closes that murder for everyone, as paying a court does.
- Serving days for a murder does not settle it with a lord's people while the
  crime is still in the books.
- Guards act for the law and not for themselves. Robbers avenge nobody.
- Felydian is still spared, as everywhere.

## Left for later

- Nobody goes looking for the player. The rule applies when a fight with them
  begins, which is when they are too hostile to talk, or a talk or the player
  starts it.

## Tests

`tests/vengeance.rs`: how often they kill, hold or let go; yielding; who does
not avenge; a lord; the warning; paying, and when it is refused; a pardon.
The fight screen's line and button in `render/fight/tests.rs`.
