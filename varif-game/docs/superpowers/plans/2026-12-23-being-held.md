# Being held (plan track S, step S3)

From Notion "Death and Capture (Design)", approved by Casimir on 22 Dec 2026.

**Done when:** a lost fight can leave the party captive, the player has one
choice a day, and every start has a way out within ten days.

## What changes

- `varif_core::captivity` keeps who is held, by whom, since when and what was
  taken (`World.captivity`), and what is owed for a ransom (`World.debts`).
- After a lost fight the player's fate is drawn first. If it is Capture, every
  companion who went down shares it. Whoever fled is free.
- Captors take coins, weapons and trade goods. Robbers keep the coins and
  goods. The rest comes back however it ends. A story item is never taken.
- Robbers hold the party where it is, the law at the court, palace or gate of
  the town, and anyone else at their own seat.
- `Command::Captive` is the day's choice: ransom, escape, talk or wait. The
  odds of an escape are shown, and are drawn with `rng::derive`.
- A companion who got away frees the others on the third night. Everyone is
  free by the tenth day. Every move of the clock checks, so no jump skips it.
- Commands that would take a captive elsewhere are refused with `Held`.
- The 3D and 2D views put up a page with the choices. The command-line game
  numbers them. The dev menu's Combat tab can take the party or let it go.
- The dialogue action `RepayDebt` ("Repay a ransom" in the editor), offered
  wherever someone is owed.

| PLACEHOLDER | Value |
| --- | --- |
| Longest held | 10 days |
| Rescue by a free companion | the third night |
| Escape | 30 in 100, +15 for each companion held, +20 with one free, at most 95 |
| A failed escape | a light wound |
| Ransom | 200 copper for each level, and 200 over |
| Shortest errand for a messenger | 2 hours |
| A day's talk | +5 attitude |
| A captor lets the party go at | 60 attitude, but never the law |
| A captor's seat is used within | 48 hours' ride |

Every word on the page and in the journal is PLACEHOLDER too.

## Readings

- Food, water and wood stay with the party, and so does anything no merchant
  deals in. Without that a captive could starve once free.
- Horses, oxen and the wagon the party drives stay with it as well. The page
  does not say. A captor who takes them past the falls takes the animals too,
  though the party could not. A seat in somebody else's caravan is lost.
- What robbers keep is carried by the one who leads them, so beating them
  later gives it back.
- A captor is the law when they hold a guard's role.
- Nobody of the captor's own faction pays a ransom.
- A companion is never taken alone, since the page only tells of the Pylgrym
  being held.
- A spirit that haunts the player waits until the party is free.

## Left for later

- Paying the law, or serving days (S4). Until then the law holds the party
  like anyone else, up to the tenth day.
- An unpaid ransom has no consequence yet.
- Whoever the party captures is still only an event (S7).
- Talk that would start a fight does nothing while held.

## Tests

`tests/captivity.rs`: from every start with no companions, coins or friends,
waiting ends within ten days; what is kept comes back however it ends; story
items are never taken; a save made while held loads; a jump of the clock does
not skip the way out; one choice a day; the odds; ransoms and debts.
