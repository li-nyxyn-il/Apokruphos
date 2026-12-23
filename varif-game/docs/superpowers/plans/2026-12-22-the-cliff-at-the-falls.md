# The cliff at the falls (trade plan, Q7)

The road north goes over the falls, and no horse or wagon can climb the
steps there. This step makes the falls a place of two halves, foot and top,
with stables on each side and a pulley for goods.

Done when a mounted party sells its horses at the foot, climbs, and buys
again at the top; the same holds coming south; and everyone passes on foot.

## What changes

- The falls have a town grid of their own, with a Gate at the foot facing
  Sthepenhall and a Northern Gate at the top facing Yhlgrym. Steps join the
  two halves. `TownGrid.cliff` is the row the cliff stands on.
- An animal or a driven wagon stops the party at the steps. They can be sold
  at the stables on that side, a wagon can be left, and an animal can be
  turned loose with `Command::Drop`, or Leave on the Pack page.
- What the party carries beyond 40 a person goes by pulley, at a copper for
  each 100 weight or part of it.
- The stables on both sides belong to the Hylvynhani city magistracy. They
  ask 450 for a horse and pay 60, which is dearer than the towns.
- Merchants' caravans leave the falls both ways, and a hired place only
  opens from the side it leaves from.
- `check-data` refuses a caravan that would have to pass a cliff.
- The falls move from Shentzlia and County Yhlvyn to Maphlia and County
  Hylhani (Casimir, 21 Dec 2026), and County Yhlvyn's note says so.

## What the move alters

- No stall at the falls opens on Seldyn, the Maphlian day of rest.
- Crimes there are County Hylhani's to answer, no longer County Yhlvyn's.
- The map and the journal name the region as Maphlia.
- No quest or deed in the data names the falls' region.

## Readings

ASSUMPTION: what each person can carry unaided goes up the steps free.

ASSUMPTION: a party standing at the falls on no side, as in an old save,
passes.

PLACEHOLDER: the grid and its sites, the two stablehands (made with
`gen-npcs`), their purses and stock, what they ask and pay, and the caravans'
days.

## Left for later

- Games already begun keep the falls they were made with.

## Tests

`tests/cliff.rs`: no horse, ox or wagon past the cliff either way; everyone
on foot; the pulley's price; turning an animal loose; the stables' terms;
caravans from each side; a save made riding north of the falls.
