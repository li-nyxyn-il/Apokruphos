# Golden-hour slice v4 (12 Dec 2026)

Approved golden-hour lighting pass for the **first fight on real tiles** slice. Casimir's feedback on v3: harsher shadows; a little warmer and less yellow; a little more green overall. He likes v3 more than v2. v1-v3 untouched. Uniform lighting, palette v2.3 only, no API calls.

**Kaenyn note:** the Kaenyn sprite in this slice is the **generated SL-001 stand-in**, not the hand-redrawn 32×32 final.

## Tiles
Start from the thinned day tiles (v2 Option B). Then **grow Shade**: each Shade patch grows one ring into adjacent Mid pixels on its lower-right (shadow) side, never onto the tile border, so seams hold. Then remap the 4 day steps.

| Ramp | Shade | Mid (base) | Lit (thinned tips) | Highlight (rare) |
| --- | --- | --- | --- | --- |
| **v4 chosen** | #404629 Needle Mid (dark green) | #BE8B54 Lamp Gold (H31, orange-amber) | #D6AA5C Star Gold | #E5C695 Sunset Gold |
| alt-b | #2D4C19 Basin Green Shade (greener) | #BE8B54 Lamp Gold | #AA885C Spire Gold | #E5C695 Sunset Gold |
| alt-c | #2A2E1B Needle Dark (darkest) | #BE8B54 Lamp Gold | #D6AA5C Star Gold | #E5C695 Sunset Gold |
| v3 (reference) | #8C6F45 Straw Mid | #C59B44 Ptormyk Grass Sun (H40) | #D6AA5C | #E5C695 |

Why: Lamp Gold is the same lightness as Ptormyk Grass Sun but hue 31 instead of 40, so warmer and less yellow. The green lives only in the Shade step; the base stays warm, so the field still reads golden hour, not day.

### Pixel shares (opaque 256 px per tile)
| Tile | Mid (v3 was 73-79%) | Shade (v3 ~6-10%) | Lit | Highlight |
| --- | --- | --- | --- | --- |
| d01 | 68.8% | 16.4% | 13.7% | 1.2% |
| d02 | 58.6% | 25.0% | 14.8% | 1.6% |
| d03 | 64.5% | 20.7% | 13.3% | 1.6% |
| d04 | 65.6% | 19.5% | 13.3% | 1.6% |

Same shares for alt-b and alt-c. All tiles have exactly 4 colours.
Files: `tiles/tile_grass_d0N-grown_day_t1.png` (grown, day colours), `-v4_`, `-alt-b_`, `-alt-c_`.

## Kaenyn
- Sprite: `chars/char_kaenyn-rim4_idle_se_golden_t1.png` = v3 rim sprite (#EFD7A5 rim) with the rim thickened to 2 px on the head and shoulders (rows 0-12): for each rim pixel, the opaque pixel directly to its right also becomes #EFD7A5. 13 pixels added. (Thickening in all inward directions flooded the face, so only the right neighbour is used.)
- **Cast shadow:** `chars/shadow_kaenyn_cast_golden.png` (65x56) + `.json` anchor. Sun west / upper-left, shadow runs east / lower-right along the iso ground axis (2,1). Length 1.75x the figure height (32 px), about 56 px along the axis. Billboard projection: each sprite pixel is dropped to the feet line and thrown along the axis by its height. Flat, hard-edged, **#10271B Forest Shade** (darkest green that still reads as shadow; #0D0A0B is harsher but reads as a hole). Painted only on ground pixels, never over the figure.
- The shadow does not fit in the 32x32 character canvas, so it is a separate overlay. Draw it before the sprite at sprite origin minus the anchor (0,0).
- Kaenyn here is the generated SL-001 stand-in (run 5 SL-001 SE v01 candidate), **not** the hand-redrawn 32×32 final.

## Previews (`previews/`)
- `sidebyside_day_v3_v4_labelled_4x.png` (3888x820): day | v3 | v4 chosen
- `sidebyside_day_v3_v4_1x.png` (972x196)
- `alternatives_v4_labelled_4x.png`: v4 chosen | alt-b | alt-c
- per-panel `scene_*_1x.png` / `_4x.png`

## Atlas
`atlas/varif_slice_gh_v4_t1.png` + `.json`: 24 sprites = v3's 18 + 4 v4 tiles + v4 rim Kaenyn + cast-shadow overlay (`prop_kaenyn-castshadow_golden_t1`). `--extrude 1 --max-size 256`. **1 page, 256x128**, fill 53.3%, palette check PASS, 33 colours.

## Checks
- palette_check: all tiles, grown day tiles, Kaenyn, shadow overlay, atlas and all previews PASS (43 files earlier, warnings only for missing mode token).
- seam check (`scripts/seam_v4.py`, `seam_report.json`): grown day, v4, alt-b, alt-c all PASS.

## Rebuild
```
cd v4/scripts
python3 build_v4.py
python3 seam_v4.py
python3 build_scene_v4.py
```
