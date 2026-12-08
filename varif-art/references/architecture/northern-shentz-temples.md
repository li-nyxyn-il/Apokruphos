# Northern Shentz temples — architecture reference

**Status: reference, not lore canon.** Casimir sent this image on 8 Dec 2026 as a reference for northern Shentz river basins and said to "take the structures as reference for northern shentz temple architecture". Nothing here settles who built these temples, whom they are dedicated to, or how they relate to Vinhili-Shentz (mountain Shentz), old Yhlgori or any other named building tradition. **Zeno owns lore.** Treat every label below as a visual description.

Image: `references/architecture/northern-shentz-temples-ref.jpg` (same file as `references/biomes/northern-shentz-river-basin-ref.jpg`, 1792×1008).

## What the image shows

A green river basin in a rock-walled canyon. Behind the canyon, on a raised grassy terrace, stands a cluster of stepped stone pyramids with temple rooms on top. Green, rounded mountains rise behind them under a clear blue sky. Northern Shentz is modelled on northern Nevada and southern Idaho: mostly dry, but very green around river basins (Casimir).

## Visible features

**Stepped tiers and counts.**
- Each large pyramid is built from stacked, flat-topped tiers that step inward as they rise. Counting the horizontal ledges on the faces of the two largest pyramids (the centre one and the one to its right) gives **about 5 to 6 tiers** below the top shrine. Counted by eye from the image; perspective and overlap make it approximate.
- The smaller pyramids on the left and in the middle distance have **about 3 to 4 tiers**.
- Low platform buildings at the foot of the pyramids have **1 to 2 tiers**.
- Tier faces are near-vertical, with a narrow ledge at each step. The faces are divided into rectangular panels with shallow relief bands (geometric fret or scroll patterns, hard to read at this size).

**Central stairways with balustrades.**
- Each pyramid has **one broad stairway running straight up the centre** of its front face, from the terrace to the top shrine.
- The stair is flanked on both sides by **raised balustrades** (stair cheeks) that climb with it and read as lighter strips against the steps. On the largest pyramids the balustrades appear to widen or end in blocks near the top.
- Step lines are fine and numerous; in pixel art they become a 2:1 stair of single-pixel steps.

**Top shrine rooms with doorways.**
- On top of each large pyramid sits a **rectangular shrine room** with a flat roof and a heavy projecting cornice.
- The shrine has two registers: an upper band of small recessed square panels, and a lower band of **tall, dark rectangular doorways**. The main shrine shows **3 doorways on its front face** and 2 or more on its side face.
- Some smaller buildings lower down are single-storey shrine halls with the same doorway pattern (for example the building to the right of the main pyramid, with 3 doorways).
- The doorway interiors are dark brown-grey, not pure black.

**Stone colour and weathering.**
- The stone is a **warm buff to tan sandstone**, lighter and more golden where the sun hits (upper left) and grey-brown in shade (right faces).
- Surfaces look **weathered and mottled**: patchy tone, darker streaks, softened edges. Joints between blocks are visible as thin dark lines.
- Colour samples (OKLab nearest v2.2 swatch, distance):

| Part | Sample | Nearest v2.2 swatch |
| --- | --- | --- |
| Sunlit tier face, main pyramid | `#B49776` | Ornament Gold `#BA9974` (0.012) |
| Sunlit tier face, right pyramid | `#B69975` | Ornament Gold `#BA9974` (0.006) |
| Sunlit tier face, lower, main pyramid | `#9D8B64` | Spire Gold `#AA885C` (0.021) |
| Shrine front, lit | `#BDA381` | Lime Lit `#BFA991` (0.023) |
| Shaded tier face, main pyramid | `#3C3F3D` | Near Mass `#3D3B44` / Grass Shade `#3A3F31` (0.021) |
| Shaded shrine side | `#595651` | Granite Mid `#55534A` (0.015) |
| Stair treads (mid) | `#5B5737` | Grass Mid `#56593B` (0.009) |
| Canyon wall, lit | `#AE8D6A` | Spire Gold `#AA885C` (0.021) |
| Canyon wall, shade | `#514438` | Straw Shade `#513F29` (0.023) |

**How the temples cluster.**
- The temples stand **together on a flat grassy terrace above the canyon rim**, set back from the edge. I count **about 10 to 12 structures**: two large pyramids (centre and right), about five medium ones, and several small platforms and halls between them.
- They are arranged loosely in rows along the terrace, not on a strict grid, with **trees and shrubs growing between them** and grass running up to their bases.
- The canyon cuts through the foreground, with steep rock walls dropping to a deep blue river. The foreground slopes are lush grass (the source of the Basin Green ramp in palette v2.3).

## Translation for the iso pixel pipeline

Grid: 32×16 diamond floor tiles, 2:1 isometric. One height step = 16 px; a 32×32 character is 1 world unit tall, two tile-heights (`sprite-tile-spec.md`). All sizes below are **suggestions to tune in a test sprite**, not measurements.

| Asset | Footprint (32×16 tiles) | Canvas (w × h) | Height above ground | Notes |
| --- | --- | --- | --- | --- |
| Small platform shrine (1–2 tiers, shrine hall) | 2×2 | 64 × 80 | 2–3 steps (32–48 px) | Canvas = footprint depth (32) + height + a little roof |
| Medium stepped pyramid (3–4 tiers + shrine) | 3×3 | 96 × 128 | 4–5 steps (64–80 px) | Central stair on the front face |
| Grand stepped pyramid (5–6 tiers + shrine) | 5×5 | 160 × 208 | 7–8 steps (112–128 px) | Shrine adds about 1.5–2 steps; doorway about 1 character tall |

- **Stair.** Draw the central stair as a 2:1 pixel stair down the middle of the front face, about a quarter of the face width, with a 1 px lighter balustrade on each side (Ornament Gold or Lime Lit on the lit side, Sandstone in shade).
- **Tiers.** Each tier is one height step (16 px) where the sprite can afford it; on the medium pyramid, merge to fewer, taller tiers so the silhouette still reads at Tactical zoom.
- **Relief panels.** At 32 px per tile, a tier face is only a few pixels tall, so suggest carved detail as single-pixel darker flecks (Sandstone or Straw Shade) rather than drawn patterns.
- **Doorways.** 2–3 px wide, 4–6 px tall on the grand shrine, filled with Canyon Shade `#2E2117` or Warm Black `#0D0A0B`.

**Stone palette mapping (existing colours, no new swatches needed):**

| Role | Swatch | Hex | Mode |
| --- | --- | --- | --- |
| Sunlit face, main lit tone | Ornament Gold | `#BA9974` | core |
| Sunlit face, secondary / lower tiers | Spire Gold | `#AA885C` | day |
| Brightest lit edges, shrine cornice | Lime Lit | `#BFA991` | day |
| Mid tone, weathered patches | Straw Mid / Sun Stone | `#8C6F45` / `#927955` | day / core |
| Shaded face | Sandstone | `#665741` | core |
| Deep shade, recesses, block joints | Canyon Shade | `#2E2117` | core |
| Cool grey shade (optional, shaded shrine side) | Granite Mid | `#55534A` | day |
| Doorway interior | Canyon Shade / Warm Black | `#2E2117` / `#0D0A0B` | core |

Spire Gold is the old Yhlgori spire colour in palette v2.1. Here it is only a colour match for the stone; that does not make these temples old Yhlgori. Zeno owns that question.

Grass around the temples: Basin Green ramp (v2.3, day) for the basin floor and terrace grass; dry steppe stays on straw.

## Prompt-sheet subject lines (drafts for future shots)

Use the **Day** style block from `prompts/prompt-sheet-2026-12-08.md` in front of each line.

1. **Grand stepped temple, northern Shentz river basin (day).** Isometric 2:1 stepped stone pyramid temple on a 5×5 tile footprint: about six flat-topped tiers stepping inward, one broad central stairway up the front face with raised balustrades on both sides, a rectangular top shrine room with a flat roof, a heavy cornice and three tall dark doorways. Warm buff sandstone: Ornament Gold and Spire Gold on sunlit faces, Sandstone and Canyon Shade on shaded faces, Canyon Shade in the doorways. Weathered, mottled stone, thin dark block joints. Base sits on grass in the Basin Green ramp. Plain flat #FF00FF magenta background, no ground shadow beyond the footprint.
2. **Medium stepped temple with shrine hall (day).** Isometric 2:1 stepped pyramid on a 3×3 tile footprint, three to four tiers, central stairway with balustrades, small top shrine with two dark doorways; beside it a low single-storey shrine hall with three doorways. Same sandstone palette as the grand temple. Plain flat #FF00FF magenta background.
3. **Temple cluster on a terrace above a canyon (day, scene plate).** Isometric 2:1 view of a grassy terrace above a rock-walled canyon with a deep blue river, holding a loose cluster of stepped sandstone pyramid temples of different sizes with central stairs and top shrines, trees between them, Basin Green grass on the terrace and foreground slopes, green rounded mountains behind under a clear day sky. Look-dev plate, not a tile.

Negatives to add: no jungle overgrowth on the stone, no carved faces or statues, no painted colour on the stone, no gold leaf, no people.

## Open points

- Reference only: no lore claim about builders, dedication or style name. Zeno owns lore.
- Footprints and heights are Iyve's suggestions, to be checked in a test sprite and with Xuako for gameplay footprint.
- Whether northern Shentz temple architecture should be tied to an existing named tradition (for example Vinhili-Shentz / mountain Shentz) is for Casimir and Zeno.
