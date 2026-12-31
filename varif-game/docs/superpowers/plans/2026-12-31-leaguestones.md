# The leaguestones between Yhlgrym and Atzhaim

Casimir, 31 Dec 2026: "we need to start work on the leaguestones. there are
three important ones in this region. The one halfway between Yhlgrym and the
fork of the high road and low road, the one at the top of the first peak on the
high road, and the one at the top of the summit on the high road."

## What the book says

*A Pylgrym's Plight* has the party stop at all three.

- "a pillar of stone erected along the side of the road atop the crest of a
  hyl … a weathered block of bluestone standing as thick as a saebylwood tree
  and twice as tall as a man on horseback, engraved with runes and carved
  yhlgori script". Shentz *utukrotz*, "stone of time".
- First stone, Yhlgori: "Thus far I have come, thais far I shall go."
- First peak, Old Shentz: "Kerel un loukoztxui askitxun varive ra elb'ren
  phiosei", "When the conqueror ascended the hyls, he left as the god-walker."
- Summit: two inscriptions, one Shentz and one Yhlgori. Only the Yhlgori one is
  given: "Is this the hidden valley, so great a valley? Is this the cradle of my
  second birth?"

## Where they stand

The land here is being reshaped, and Casimir will sculpt it again. So no stone
has a height or a final cell in the data.

- **By a road** (`roads.ron`, `leaguestones: [(at: 5.9)]`): so many leagues
  along it. The fork, (1251, 1133), is 13.8% of the way along the road's line once the
  gorge is in it, and 5.9 of its 86 leagues is half of that. The stone
  stands 3 to 6 cells from the road's line, dry and on a level with it.
- **On a peak** (`leaguestones.ron`, `Peak(near, within)`): the highest ground
  round a pixel. `check-data` notes when the land still rises at the edge of
  that circle, which means the peak was moved out of it.

`WorldGen::stones` works them out from the ground once. `WorldGen::chunk` blocks
their cells and clears what grows there. A `World` has no ground, so the game
hands it the cells, as it does the roads' biomes.

## What they do

- A camp within half a league is warded from wraiths. This was so for a party on
  the road. It is now so off the road too, and on the peaks.
- Walk up to one to read it (`Command::ReadLeaguestone`; no time passes). The
  player reads it if they know the tongue, or else whoever of the company knows
  it best reads it aloud. If nobody does, the script is described and its words,
  where we have them, are shown without their meaning.

## Readings and placeholders

- The high road is not in `roads.ron`, so its two stones are reached across
  country.
- Reading takes level 3 in the tongue. Whoever is fluent in Shentz can make out
  Old Shentz on a stone, as the pylgrym does in the book. So a new Shentz
  character reads the second stone but not the first, as he did.
- The shape is built in code. The runes are strokes, not the real script.

## To do

- The words of the Shentz inscription on the summit stone (Casimir).
- The high road itself.
- A model, with the script from `varif-art/language`.
