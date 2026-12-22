# Animals you own (trade plan, Q5)

Until now a party member who rode into a fight without a horse was given one
on the spot, and a horse existed only as numbers beside its rider's name.
This step makes each horse an animal with a name, a species, an owner and a
condition, so that stables (Q6) have something to sell.

Done when a wounded horse is the same horse after a fight, a dead one stays
dead, and older saves load with the horses they had.

## What changes

- `World.horses` becomes `World.animals`, a list of `Animal { name, mob,
  owner, condition }`. `Condition` is the old `Horse` struct, renamed.
- `mount_for` looks for the rider's own first living horse. It no longer
  makes one.
- Animals rest at midnight with their owners: wounds close as before, and a
  tenth of their health comes back each day.
- `Event::HorseKilled` carries the horse's name.
- The text game's party sheet lists each animal, its owner and its health.
- A save from before this step is given its horses as it is read, once. A
  horse that had been in a fight keeps its condition, a dead one included,
  and every other member of a riding party gets a fresh one.

## Readings

ASSUMPTION: a party may still travel on horseback without owning horses,
as the plan says, but anybody without one fights on foot. Q6 closes this.

ASSUMPTION: a horse's health comes back by a tenth a day. Before this it
never came back at all.

ASSUMPTION: a follower's horse is theirs, and leaves with them. A dead
animal stays in the list.

PLACEHOLDER: the twelve horse names and the tenth a day.

## Left for later

- Buying and selling animals, and refusing a way of travel the party has no
  animals for: Q6. Until then a new game has no way to get a horse.
- Who gets a dead member's horse: Q6.
- Showing animals on the Pack page: Q6, with the stables.

## Tests

`tests/spirits_and_mounts.rs`: a party with no horses rides but fights on
foot; a wounded horse is the same after the fight, heals over days, and the
owner's other horse is untouched; a killed horse stays dead and its owner
goes on foot; an old save gets its horses once.
