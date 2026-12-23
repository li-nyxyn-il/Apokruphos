# Travelling merchants and robbery (trade plan, Q8)

Every merchant so far stands at one stall. This step puts some on the road,
and makes a robbery cost more than coins.

Done when a merchant met at the Yhlgrym market is found at the Sthepenhall
market a few days later, and a beaten foe with furs loses them.

## What changes

- Two merchants walk a round by schedule, as Iorvyn does. One goes between
  Sthepenhall and Yhlgrym over the falls, in 14 days. The other goes between
  Maphlamar and Sthepenhall, in 30. They sell at the market of each town, in
  the same hours as any stall.
- A travelling merchant asks what a good costs in the town they came from,
  and pays what it is worth in this one.
- Lukrun Baggon is at Khoratzh. He sells furs and buys salt and metal, at any
  hour of any day, wherever he is met. `Merchant.stall` is empty for him.
- The Rob fate takes trade goods from the pack as well as the coins, and any
  horse beyond the first. It leaves worn gear, food, water, firewood and
  anything with a part in a story. The winner has the lot, and
  `Event::Robbed` lists it.

## Readings

ASSUMPTION: a merchant on the road between towns is not met there, as with
anyone else who walks a round. They trade in the towns.

ASSUMPTION: Lukrun can be recruited, as his entry in the Followers tracker
says. In the party he no longer trades.

PLACEHOLDER: the two merchants (made with `gen-npcs`), their rounds, purses
and stock; Lukrun's site, age, Akstada, faction, purse and stock.

## Left for later

- Lukrun's memory loss, and why he is in Khoratzh. Both are Casimir's.
- Games already begun keep the people they were made with.

## Tests

`tests/travelling_merchants.rs`: every stretch of a round starts where the
last ended and takes as long as the walk; each market on the round; both
prices; Lukrun at night; what a robbery takes and leaves; the last horse.
