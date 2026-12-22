# Goods, prices and stock (plan track Q, step Q1)

From Notion "Merchants and Trade (Design)", which Casimir approved on 22 Dec.
This is the core of trade. There is no screen for it yet; that is Q2.

**Done when:** `Command::Trade` buys from and sells to Ishvael and Syla, and
the two Maphlian towns each have someone at a stall.

## What changes

- `data/trade.ron` and `trade.rs`: the goods, where they are cheap (75%) or
  dear (150%), the days of rest, and each merchant's stall and purse.
- A price is base times place times regard. The asking price rounds up and
  is at least 1 copper. A merchant pays half, rounded down. Regard moves
  either price by up to a tenth, and 50 is neutral.
- `Command::Trade { person, buy, sell }` closes one deal for the difference
  and takes 15 minutes. It is checked whole before anything moves.
  `World::trade_view` is what a screen will show.
- `World.stalls` keeps what a merchant has left after a deal. A stall gets a
  tenth of its full stock back a day, so an empty one is full in ten days,
  worked out from the date and not from ticks. A stall that is not in the
  save is full, so old saves need nothing.
- `Item.story` marks something with a part in a story. No merchant takes it.
- `check-data` checks `trade.ron` against the world.
- Two generated merchants, Landyn in Sthepenhall and Vylynel in Maphlamar
  (PLACEHOLDER, until Casimir names who trades there).

## Readings

- ASSUMPTION: prices round for each single item, not for the whole deal. A
  ration is worth 1 copper, so nobody buys one back.
- ASSUMPTION: a merchant's purse works like stock. What the party pays goes
  into it, and it settles back to 200 copper over days.
- ASSUMPTION: a stock of 0 is something a merchant buys but does not
  usually keep. What the party sells them is sold on over days.
- ASSUMPTION: stalls open from 6:00 to 20:00 wherever the merchant is at
  their stall (PLACEHOLDER). Syla has no schedule, so she needs the hours.
- ASSUMPTION: the day of rest goes by region, so all of Maphlia rests on
  Seldyn.
- The design asks for a shared tongue. Conversations have no such rule yet,
  so trade has none either; it should come from the same place.

## Left for later

- Trade is refused during a conversation, as most commands are. Q2 opens it
  from one.
- Jhonnohj's letter is not an item in the game yet. The quest that grants it
  should set `story: true`.
- People live in the save, so an old save does not gain the two new
  merchants. Ishvael and Syla trade in it.
- Weight limits (Q3).

## Tests

`tests/trade.rs`, and `a_broken_trade_file_is_an_error` in `check.rs`.
