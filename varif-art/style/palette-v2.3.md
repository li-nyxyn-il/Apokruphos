# Varif locked palette

**Version 2.3** — 2026-12-08 (America/Chicago). 99 colours: the 95 v2.2 colours, unchanged, plus **4 new** colours (the Basin Green ramp). Same three modes: **core / shared** (42), **night / celestia** (5), **daylight / landscape** (52). 37 named ramps (36 from v2.2, 1 new).

Companion files: `palette-v2.3.json` (compact JSON, same schema as `palette-v2.2.json`), `palette/palette-v2.3-greens.png` (swatch sheet for the new ramp, beside its nearest v2.2 colours). The other swatch formats (`.hex`, `.gpl`, `.aco`, `.ase`) and `palette-spec-v2.3.json` have **not** been exported yet.

v2.2 stays beside it, untouched, as `palette-v2.2.md`, `palette-v2.2.json` and `palette-v2.2.*`. Earlier versions stay as they were.

## What v2.3 adds

One family, measured from Casimir's northern Shentz river-basin reference (8 Dec 2026):

| Family | Ramp | New colours | Measured from |
| --- | --- | ---: | --- |
| Basin greens (river-basin grass) | Basin greens (river-basin grass) | 4 | `references/biomes/northern-shentz-river-basin-ref.jpg` |

| Name | Hex | Mask | OKLab L / a / b | Hue | Nearest v2.2 swatch (OKLab / CIEDE2000) |
| --- | --- | --- | --- | ---: | --- |
| **Basin Green Shade** | `#2D4C19` | M | 0.380 / -0.061 / +0.061 | 135° | Needle Mid `#404629`, 0.044 / 8.8 |
| **Basin Green Mid** | `#4F681E` | M | 0.481 / -0.061 / +0.084 | 126° | Needle Lit `#545B35`, 0.055 / 8.8 |
| **Basin Green Lit** | `#74852C` | M | 0.585 / -0.056 / +0.100 | 119° | Sun Stone `#927955`, 0.083 / 17.6 |
| **Basin Green Highlight** | `#929B2E` | A | 0.662 / -0.053 / +0.119 | 114° | Iris Amber `#B29866`, 0.082 / 14.8 |

Steps inside the ramp: Shade → Mid 0.104, Mid → Lit 0.105, Lit → Highlight 0.079 (OKLab).

**Measurement.** Hand-placed polygons over the grass in three zones (foreground, midground slopes, canyon rims), then an OKLCh filter that keeps grass-green pixels only (hue 90–150°, chroma above 0.05), which drops rock, dirt path, flowers and sky. The kept pixels (about 580,000) were split into four equal lightness quartiles, and each step is the OKLab mean of its quartile. Shade, Mid and Lit are those measured means unchanged (mask M). The measured highlight (fourth quartile) was `#9BA439`, only 0.066 from Grass Lit `#B9B05E`. Basin Green Highlight is that mean lowered by 0.03 L to `#929B2E` (mask A), so it clears Grass Lit by 0.092. The hue was **not** pushed warmer: a warm shift of even 4° lowered the separation of the shade and mid steps, so the warm read comes from the ramp's own hue drift (135° in shade to 114° in highlight, toward yellow-green) and from the key light.

**Separation, and an open point.** In CIEDE2000 every new swatch is at least 8.8 from its nearest v2.2 colour. In OKLab, the metric the earlier palette docs use, the Shade (0.044) and Mid (0.055) steps sit below 0.08, because the conifer Needle steps are nearby at similar lightness. Getting all four to 0.08 OKLab needs a much more saturated, cooler emerald shade (about `#1B5300`), which no longer matches the reference grass. Iyve's recommendation: keep the reference-faithful ramp and read the "about ΔE 8" target in CIEDE2000. Casimir to confirm.

**Use (rule).** **Day mode only.** Basin Green is for **river basins and wet lowland grass**: the green floors, slopes and canyon rims beside rivers in northern Shentz, and other watered lowlands. It is **not** for the dry Shentz steppe, which stays on the straw and golden-grass ramps (Straw Shade / Mid / Lit / Sun, Ptormyk Grass Sun where the Ptormyk rules apply). It is not for conifers (Needle ramp) and not a night colour. Deep pockets between blades can still use Forest Shade or Needle Dark as before.

**Cap.** Raised from 96 to **100** (Iyve's ruling, 8 Dec 2026). v2.3 sits at 99, with 1 slot spare.

## Snap test (8 Dec 2026)

Nearest-colour snap in OKLab, day subset (core + day), using the generation tool's own post-process (`art_gen.py postprocess --canvas 32x16 --palette-mode day --diamond-mask`).

| Source | Palette v2.2 | Palette v2.3 |
| --- | --- | --- |
| SL-002 day v01, 32×16 tile (run 2 review output reproduced exactly) | Spire Gold 47%, Sun Stone 39%, Straw Mid 10%, Iris Amber 4% | **Basin Green Lit 60%, Basin Green Highlight 37%, Basin Green Mid 3%** |
| SL-002 day v02, 32×16 tile | Needle Lit 76%, Straw Mid 21%, others 3% | **Basin Green Mid 90%**, Basin Green Lit 4%, Needle Lit 4%, others 2% |
| Raw grass colour `#75912E` (SL-002 raw, median `#76922E`) | Sun Stone `#927955` (0.102) | **Basin Green Lit `#74852C` (0.035)** |
| Reference grass, all three zones | Needle Lit 28%, Needle Mid 15%, Grass Lit 11%, River Teal 9%, Sun Stone 9%, Spire Gold 7% | **Basin greens 83%** (Mid 23%, Lit 22%, Shade 20%, Highlight 19%) |
| Reference grass, foreground | Needle Lit 30%, Needle Mid 17%, Grass Lit 12% | **Basin greens 86%** |

Working files: `palette/_work/` (region masks, measurements, snap outputs).

## Changelog

### v2.3 — 2026-12-08

- **8 Dec 2026, Casimir: Basin Green ramp from northern Shentz river-basin reference.**
- Added 4 colours in 1 new day ramp: Basin greens (river-basin grass) — Basin Green Shade `#2D4C19`, Basin Green Mid `#4F681E`, Basin Green Lit `#74852C`, Basin Green Highlight `#929B2E`. Total **99** (42 core, 52 day, 5 night).
- Cap raised from 96 to 100 (Iyve's ruling, 8 Dec 2026); 1 slot spare.
- Rule: Basin Green is for river basins and wet lowland grass, not the dry Shentz steppe, which stays on straw and golden grass.
- No v2.2 colour changed or removed. `palette-v2.2.*` left as they were.

### Earlier

See `palette-v2.2.md` for v2.2 (2026-11-27), v2.1 (2026-11-21), v2 and v1 (2026-11-15).
