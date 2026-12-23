# Taking captives (plan track S, step S7)

From Notion "Death and Capture (Design)", approved by Casimir on 22 Dec 2026.

**Done when:** a beaten foe can be taken captive and walks bound with the
party, one for each free companion, and can be handed over, ransomed, let go
or taken in.

## What changes

- `varif_core::captives` holds the rules. Who is captive, and who watches
  them, is on the person (`Person.captive`) and nowhere else.
- A captive is where the party is, and in nobody's town. Their own post is
  kept, for them to go home to. They are not in the party, so no fight, order
  or trade reaches them.
- Choosing Capture after a fight binds an adult when a companion is free to
  watch them. Otherwise the button is hidden and the command refused.
- `Command::Captives` lets one go, takes them in or kills them, on the road
  too. A page, opened from **Captives** on the bar, shows them all.
- Handing one over and a ransom are lines in a talk
  (`Action::GiveUpCaptive`), offered by whoever would take them.
- The dev menu's People tab takes anyone captive.

| Rule (design) | Value |
| --- | --- |
| Captives | one for each free companion |
| Slips away on a night nobody watches | 20 in 100 |
| A robber handed over | 1 silver, and a little goodwill of the county |
| Ransom | 10 silver, 2 gold for one of a Line |

| PLACEHOLDER | Value |
| --- | --- |
| The county's goodwill for a robber | hostility down 2 |
| Those who paid a ransom remember it | hostility up 5 |
| Attitude for each night kept, and for being let go | 5, 15 |
| Attitude at which one asks to join | 50 |

Every word is PLACEHOLDER too.

## Readings

- A night is watched when someone keeps the night watch by a fire. At an inn
  nobody does.
- A captive whose own companion is lost gets away, even if another is free.
  All of them do when the party is beaten or held.
- Anyone but a robber handed to the law is let go. If the player's side
  opened the fight, that is an assault. If theirs did, it is nothing.
- A robber the law has is gone from their road. Robbers are nobody's to buy
  back.
- Someone of a Line is paid for by that Line; anyone else by a faction they
  belong to.
- A captive does not talk, so nothing a quest has them say can happen while
  they are bound. Felydian can be taken like anyone, and still not killed.
- A captive has yielded, so killing one is the same grave act as killing a
  foe who yields: the first time only warns, and the second lowers the
  player's standing with the Phionyx.
- Letting a captive go starts a small honoured tale, once for each place, so
  nobody makes a name by catching and freeing the same person.

## Left for later

- Selling one (S8).
- A captive drawn walking beside the party.

## Tests

`tests/captives.rs`: a beaten foe is bound, one to a companion; never in two
places; adults only; losing the one who watches; no part in a fight; 200
nights watched and not; let go, taken in, killed, handed over, ransomed; a
save made with captives. The page opens and closes in `render/captivity.rs`.
