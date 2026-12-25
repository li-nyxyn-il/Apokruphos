# Looking up at the stars (U4)

Spec: Notion, "Night Sky, Constellations & Stargaze Mode Spec (Draft)".
Plan: Notion, "Night Sky and Stargazing: Implementation Plan (Track U)".

## Steps

1. A Star Chart is a good in `data/trade.ron` (`star-chart`, weight 1, 40
   copper). `World::carries_star_chart` finds one in anyone's pack.
2. `view3d/stargaze.rs` holds `Stargaze`, a look laid over `CameraRig` and any
   talk framing. It never changes the rig, so the old view comes back exactly.
3. N, or the HUD's Stargaze button, looks up. N, Esc or the button looks down.
4. `talk::Looking` is the view as drawn, with the look at the stars in it.

## Rules

- It takes a Star Chart, a night, and a sky that is clear or hazy. The HUD
  says which is missing.
- The party stands still meanwhile. V and the wheel do nothing. The mouse, a
  right drag or a finger looks round.
- It ends by itself at dawn, under cloud, when the chart is gone, and when a
  fight, a talk, a page or the map takes the screen.
- The view is 60 degrees wide, looks from 5 to 85 degrees up, begins at 45,
  and takes 0.6 seconds to go up. These are PLACEHOLDERs, as is the price.

## Not done

No stall sells a chart and nobody gives one yet: that comes with the chart's
lines and names (U5). Until then the dev menu gives one.
