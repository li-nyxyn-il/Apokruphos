# Arrest and courts (plan track S, step S4)

From Notion "Death and Capture (Design)", approved by Casimir on 22 Dec 2026.
The punishments are a stand-in.

**Done when:** a wanted player is stopped at a town's gate and can give
themselves up, pay, turn back or fight; each crime can be paid for or served,
and one that has been leaves no grievance.

## What changes

- `varif_core::law` works out what a town asks for the player's open crimes
  (`World::sentence_at`), and holds the stop at the gate (`World.stop`,
  `Command::AnswerGuards`).
- Guards stop the party as it comes in at their gate, only when the player is
  wanted there. Until they are answered every other command is refused with
  `Stopped`.
- A guard or a magistrate in the town can be told too, from the hub of a talk
  (`Action::AnswerToLaw`). That halves the days or the price.
- Days are served as a captive of the law. The captivity ends when they are
  served, and the price can be paid at any time before that, from the coins
  the law is keeping or by a friend.
- Paying or serving sets `CrimeStatus::Paid` in every faction's book, which
  ends the grievance.
- Getting away leaves the crimes open and adds one, of the new kind `escape`.
- The generator has a `guard` role. Two guards stand at each gate of
  Sthepenhall, the Falls, Yhlgrym and Atzhaim, in the guard's office of their
  county.
- The dev menu's World tab records a crime, and stands the party before the
  guards.

| Crime | Price | Days |
| --- | --- | --- |
| Trespass | 2 silver | 1 |
| Theft | 4 silver | 2 |
| Assault | 8 silver | 4 |
| Murder | 2 gold | 10 |
| Escape (PLACEHOLDER) | 4 silver | 2 |

Price and days are higher by the victim's office, as the grievance is. Days
stop at ten.

| PLACEHOLDER | Value |
| --- | --- |
| Wanted at | 4 of felt severity: a fresh theft, or two trespasses |
| `escape` | severity 4, half-life 14 days |
| Guards | the twelve of them, level 3, unarmed, always at their gate |

Every word is PLACEHOLDER too.

## Readings

- A town answers for crimes done in it or anywhere in its county.
- Giving yourself up halves the days, at the gate as in a court. Paying at the
  gate is the whole price; paying in a talk is half.
- Only the player gives themselves up. Companions wait outside and nobody
  comes to break them out, so a sentence replaces the third night's rescue.
- A lost fight at the gate brings the whole sentence. A party that runs is
  back on the road.
- The murder of the head of any faction has no price. The player serves their
  days for it once. It stays open and is still held against them until a
  pardon, but the law does not stop them for it again.
- The law takes nobody it has no sentence for.
- A companion lost on the road is no matter for the law.
- A town with no living guard at its gate stops nobody. Haskel, whose first
  loyalty is to a Line, does not count as one.
- ASSUMPTION: Yhlgrym lies in no county in the data. Its guards serve Yhlvyn
  County, as Orric, who sits at its court, does.

## Left for later

- Guards at the gates of towns off the drawn slice.
- Crimes seen inside a town do not bring the guards at once, only at the gate.
- A pardon still comes only from a quest or the dev menu.
- Killing on capture is S9's.

## Tests

`tests/law.rs`: each crime paid for and served; a paid crime moves no
hostility; an empty purse has a way through; nobody is arrested twice for one
crime; every other command waits; a save made at the gate; turning back; a
fight won and lost; offices and heads; escape; paying from the cell;
jurisdiction; every gate on the slice is guarded.
