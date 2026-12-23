# Selling a captive (plan track S, step S8)

From Notion "Death and Capture (Design)", approved by Casimir on 22 Dec 2026.

**Done when:** a captive can be sold by going to a slaver and saying so, it
costs the player what the design says, and no screen or list ever shows a
person as goods.

## What changes

- `varif_core::slaver` holds the rules, and `Person.sold` who was sold.
- Two actions of a conversation: `SellCaptive` and `BuyBack`. The lines are
  offered by whoever has `slaver: true` in their file.
- One slaver, and a place for him to wait: the start of the river road in
  Sthepenhall.
- The dev menu's People tab sells anyone.

| Rule (design) | Value |
| --- | --- |
| Paid | 5 silver, or 1 gold for one of a Line |
| Every companion | thinks 15 less of the player |
| The tale | feared: a county's, or all the Neck's for one of a Line |
| Their own people | hold it as heavy as an assault |
| Had back | within 10 days, for twice the price |

| PLACEHOLDER | Value |
| --- | --- |
| The slaver | Korvin, a name and face made up for this |
| "Already thinks little of the player" | attitude under 40, before the sale |

Every word is PLACEHOLDER too.

## Readings

- The design puts the slaver on the river road south of Sthepenhall. Nobody
  can be talked to on the road itself, so he waits where it begins.
- Whoever is bought back goes home free. They are not the player's captive
  again.
- Buying someone back mends nothing else: the grievance, the tale and what
  the companions think all stay.
- No county and no town records a sale. The person's Line, their order and
  the others they belong to do.
- Felydian is never taken by a slaver, as nobody can kill them.
- A head of a Line who is sold keeps the seat, since they are not dead.
- Out of reach means that only a quest can find them. No quest does yet.

## Left for later

- The design says a few companions may not mind. Nobody in the data says who,
  so for now all of them do.

## Tests

`tests/slaver.rs`: the warning, the price, the tale, the companions, the
grievance and the law's silence; one of a Line; who leaves that night; having
someone back in time and too late; a quest that closes and goes on; saves;
who can never be sold; and no pack or list of goods that names a person.
