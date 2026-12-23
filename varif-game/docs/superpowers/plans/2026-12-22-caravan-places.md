# Paid places in a caravan (trade plan, Q4)

A riding horse costs 300 copper and the party starts with 10. This step lets
a party that owns nothing travel faster than on foot: it buys places in a
merchants' caravan, or stands guard and rides free.

Done when one person can ride from Sthepenhall to the falls for 9 copper, an
attack on a caravan the party guards opens one fight, and a save made on the
way loads.

## What changes

- `data/trade.ron` lists the roads caravans go (`caravans`). One leaves every
  third day. `check-data` finds a line with nobody to ask, no road, or a day
  that never comes.
- Any merchant in a town a caravan leaves from can be asked "When does the
  next caravan leave?". The answer is a dialogue node made on the spot, so
  the 3D window and the text game show it like any other talk. On the day
  itself it offers places at the fare, if the party can pay, and guard duty.
- `World.ride` holds the places. While it is there the party travels by
  caravan, toward the caravan's next stop only. Other roads, stepping off the
  road and changing the way of travel are refused, with the reason.
- `Command::LeaveCaravan` gives the places up, in a town or on the road. The
  3D window has a "Leave caravan" button while the party rides, and the text
  game has `uncaravan`. Travel in the 3D window goes the caravan's way
  whatever is picked on the map.
- The fare is 1 copper for every 5 leagues or part of 5, each. It has room
  for 100 weight. Guards have room only for what they carry.
- When something attacks, guards fight. For those who paid, the caravan's own
  guards drive it off (`Event::CaravanDefended`).

## Readings

ASSUMPTION: "along the main road" is these lines: Sthepenhall to the falls,
Sthepenhall to Maphlamar and back, Yhlgrym to the falls, Yhlgrym to Atzhaim.

ASSUMPTION: a longer way goes town by town, and the caravan waits a day in
each. It then goes on without the party, and the fare is lost. The same day
of grace holds in the town it leaves from.

ASSUMPTION: 100 weight is for each fare, not for the whole party.

ASSUMPTION: someone who joins the party on the way rides along for nothing.

PLACEHOLDER: the days each line leaves, the day of waiting, and what the
merchant and the player say.

## Left for later

- Caravans from the falls: there is nobody there to ask until its stables
  are built (Q7).
- A caravan drawing a quarter more encounters, from the animals design.

## Tests

`tests/caravans.rs`: the fare; every third day; 9 copper from Sthepenhall to
the falls; who is offered what; what the caravan refuses and what leaving it
costs; guards get one fight and payers none; the wait in a town on the way; a
save on the way; the data check. In varif-bevy: Travel goes the caravan's
way, and the button shows while riding.
