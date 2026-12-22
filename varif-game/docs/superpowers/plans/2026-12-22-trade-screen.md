# Trade screen (plan track Q, step Q2)

From Notion "Merchants and Trade (Design)", section "The trade screen". Q1
gave merchants goods and prices, and Q3 gave packs a weight. Neither could
be reached from the 3D game.

**Done when:** asking a merchant "Show me what you have." opens a screen
with both sides of the trade, and a deal can be made and closed on it, on a
phone too.

## What changes

- Every merchant in `data/trade.ron` is offered the topic at each hub
  (`dialogue::trade_choice`), as the litany is. It has an action of its own,
  `Action::ShowWares`, so later rules can tell it from other lines. It gives
  `Event::WaresShown`, or `Event::StallShut` with the reason at night, on the
  day of rest and away from the stall. The conversation stays open.
- `Command::Trade` with the person being talked to, and `Command::Drop`, are
  allowed during a conversation. Everything else is still refused.
- `World::party_pack` lists what the party carries, with weights.
- `render/trade.rs` is the screen: the merchant's goods, the party's, both
  purses, the load now and after the deal, "cheap here", "usual price" or
  "dear here" on each good, and what the merchant's regard does to prices.
  Plus and minus make up one deal, which is closed in one go. The two sides
  stack in a narrow window.
- The same screen without a merchant shows the party's own packs. I or the
  HUD's Pack button opens it. On either, "Leave 1" leaves a thing behind,
  after asking once. The 3D game had no way to do that, and an overloaded
  party could not set off.
- `PackOpen` works as `JournalOpen` does: the screen has the keys and the
  pointer, and the clock waits. The input, clock and look systems now ask
  `OpenPages`, and `JournalGesture` is `PageGesture`.
- CLI: `wares`, `buy <n> <thing>` and `sell <n> <thing>`, by any of a
  thing's names, in a conversation too.

## Readings

- ASSUMPTION: the player's words, "Show me what you have.", come from the
  design. The merchant gives no spoken answer of their own.
- ASSUMPTION: a merchant whose stall is shut is still asked, and says why.
- ASSUMPTION: things are left behind one at a time, and are gone.
- PLACEHOLDER: colours, sizes and the I key.

## Left for later

- No check for a shared tongue. The design lets people trade by pointing.
- Animals are not on the screen until the stables (Q6).

## Tests

`tests/trade.rs`, `render/trade.rs`, `render/journal.rs` and the CLI's
`main.rs`. The tests in `render/trade.rs` run Bevy's real interface layout at
360 and 800 pixels wide.
