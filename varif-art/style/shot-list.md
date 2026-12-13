# Shot list

[[apokruphos-documents-hub]]

Opened 2026-11-16 (America/Chicago). First set confirmed the same day: Kaenyn Audsen's Tier-1 idle sprite, and one isometric meadow-grass floor tile in day and night modes. Grid and canvas are in `sprite-tile-spec.md`. Filenames follow `naming-convention.md`.

Do not invent subjects. Kaenyn Audsen is the style guide's named example sprite. Audsen Line colour tendency is maroon and gold. There is no heraldry; backlog banners are Line colour marks, not coats of arms.

## First set — status `todo`

| id | asset | tier | canvas | frames | palette mode | status | notes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SL-001 | Kaenyn Audsen idle | 1 | 32×32 | 4 frames × 4 facings (`se`, `sw`, `ne`, `nw`), 200 ms each (default) | core | todo | Red-blood; fair skin; ice-blue natural eyes, not inverted; gold-ornamented armour; red paludamentum; Audsen maroon and gold from the core cloth and metal ramps. Pivot: feet, `(0.5, 0.0)` Y-up. Catalogue facing: `se`. Files: `char_kaenyn_audsen_idle_{dir}_{frame}_t1.png`. |
| SL-002 | Meadow grass floor tile | 1 | 32×16 diamond | 1 still frame (`00`) | day and night | todo | One footprint, two lighting passes: `tile_grass_meadow_00_day_t1.png` (core + daylight grass ramp) and `tile_grass_meadow_00_night_t1.png` (core + darker grass steps and void; no Day sky, no Grass Sun, no Blood red sky on the ground). Pivot: diamond centre, `(0.5, 0.5)` Y-up. |

Sixteen character files and two tile files complete this set.

## Backlog — not in the first set

These rows are implied by the style guide's zoom tiers, biome notes, and night-sky stack. They are listed so next week's review has something to measure against. Status stays `backlog` until a row is promoted.

| id | asset | tier | canvas | frames | palette mode | status | notes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SL-010 | Kaenyn Audsen tactical LOD | 2 | 16×16 | 4 facings, frame count unset | core | backlog | Silhouette, helm or hair mass, cloak colour. Eyes may collapse to one pixel or disappear. A new asset, not a filtered shrink of SL-001. |
| SL-011 | Unit token, Audsen | 3 | 16×16 | still, facing unset | core | backlog | Helm, cloak, shield; caste tint on the body; no face. Line colour as a contiguous block, not a crest. |
| SL-012 | Line banner or strategic icon, Audsen | 4 | 8×8 or 16×16 (default still open) | still | core | backlog | Colour-tendency mark in maroon and gold. No body, no coat of arms, no heraldry. Must read at about 16–24 CSS pixels on the phone floor. |
| SL-013 | Red-star sky layer | 1 (flatten at 3–4) | plate or sparse sheet, size unset | still plates; constellations swap from night to night | night (core + night / celestia) | backlog | Separate layer, not painted into the terrain. Style-guide stack: (1) void field, (2) red star field, (3) constellation overlay using only groups already catalogued (the Dragon, the Lamb, the Fox, the Hare, the Raven, the Crow, Creation's Chisel, the Blood Sage), (4) moon / omen pass, used sparingly. Default stars are Signal Red and Star Red, not gold, not white, not cool blue. |
| SL-014 | Further meadow terrain | 1 | 32×16 floor; blocks 32×32 for 1-step | still | day and night | backlog | Straw edges, rare fireweed accent, water / lake tile from the meadow notes. A 1-step block if a lip or low wall is needed. |
| SL-015 | Other biome floor tiles | 1 | 32×16 diamond | still | day and night | backlog | One tileset per style-guide biome, sharing core stone: alpine granite, conifer valley, desert canyon, Appalachian ridge. |
| SL-016 | Shared architecture | 1 | 32×16 floor; 32×(16+16n) walls | still | day and night | backlog | Roads, keeps, cut ashlar. Cold Ashlar, Cliff Teal, and the warm-stone ramp in every biome, so a Line keep does not change hue family when the map tiles do. Hexagonal Krypts stay later, as in the style guide. |
| SL-030 | Riderless horse | 1 | 48×48 | idle 4 × 200 ms; walk 6; trot or gallop 6; × 4 facings | core | backlog | Footprint 1×2 along facing (AABB 48×24). Pivot footprint centre `(0.5, 0.25)` / `(24, 12)`. Files: `mob_horse_riderless_{action}_{dir}_{frame}_t1.png`. Sidecar `"footprint": [2, 1]`, `"kind": "mount"`. |
| SL-031 | Horse and rider | 1 | 48×48 | same as SL-030 | core | backlog | Same footprint and pivot as SL-030. Rider drawn on the same sprite (no separate layer). Compact silhouette — 24 px above footprint north tip. Files: `mob_horse_ridden_{action}_{dir}_{frame}_t1.png`. |
| SL-032 | Wagon, unhitched | 1 | 48×48 | idle 2 × 200 ms; × 4 facings | core | backlog | Footprint 2×1 (AABB 48×24). Pivot `(0.5, 0.25)` / `(24, 12)`. Files: `prop_wagon_unhitched_idle_{dir}_{frame}_t1.png`. Sidecar `"footprint": [2, 1]`, `"kind": "vehicle"`. |
| SL-033 | Caravan (wagon + two-horse team) | 1 | 64×64 | idle 2 × 200 ms; move 4 × 200 ms; × 4 facings | core | backlog | Footprint 3×1 including the team (AABB 64×32). Pivot `(0.5, 0.25)` / `(32, 16)`. Single sprite for wagon+team; long trains = multiple caravan sprites. Files: `prop_caravan_team_{action}_{dir}_{frame}_t1.png`. Sidecar `"footprint": [3, 1]`, `"kind": "vehicle"`. |

## Mythic items — added 2026-11-16

All Four Swords exist in the game as mythic-tier items, extremely rare and powerful artifacts. Show mythic icons at 48 or 64 px; 32 px loses the detail.

| id | asset | tier | canvas | frames | palette mode | status | notes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SL-020 | Niaviopti, the white sword | item | 32×32, 48×48, 64×64 | still | core metals + torchlight/sunset oranges | draft | Aiden's saber in APP. White and orange. Pearl pommel with a faint orange glow. Files use the optional size token before tier: `item_niaviopti_s32_t1.png`, `item_niaviopti_s48_t1.png`, `item_niaviopti_s64_t1.png` (0 off-palette pixels). A dedicated pearl and white-gold ramp is due in the next palette pass. |
| SL-021 | Myhkiyas, the black sword | item | 48×48 and 64×64 | still | core | backlog | Black and gold. No reference image yet. Files: `item_myhkiyas_s48_t1.png`, `item_myhkiyas_s64_t1.png`. |
| SL-022 | Loukoztxui, the red sword | item | 48×48 and 64×64 | still | core + night reds | backlog | Red and black. No reference image yet. Files: `item_loukoztxui_s48_t1.png`, `item_loukoztxui_s64_t1.png`. |
| SL-023 | Kraiaghautz, the pale sword | item | 48×48 and 64×64 | still | core | backlog | Pale and black. No reference image yet. Files: `item_kraiaghautz_s48_t1.png`, `item_kraiaghautz_s64_t1.png`. |

Promote a backlog row into a dated first-set (or next-set) table when it is scheduled to be drawn. Do not add named characters, Lines, or constellations that are not already in the style guide.
