# Sprite and tile spec

[[apokruphos-documents-hub]]

Draft 1 — 2026-11-16 (America/Chicago). Engine-neutral. Companion to the style guide (draft 2, tile grid updated the same day).

This document locks the floor grid and the character canvas that the style guide left open, and records production defaults for anything still unconfirmed. A value marked **default** may change before a first atlas is cut; a value marked **confirmed** should not change without revising this spec, the style guide, and the shot list together.

Related files: `style-guide.md`, `naming-convention.md`, `shot-list.md`, `palette-v2.3.hex` (v2.3, 99 colours, cap 100).

## Confirmed

- **Projection.** 2:1 isometric floor. Three-quarter characters at Tiers 1–2, as in the style guide.
- **Floor tile.** 32×16 pixel diamond. Same pixel budget as the retired 16×16 square default.
- **Character canvas.** 32×32. Two tile-heights tall (32 ÷ 16).
- **First assets.** Kaenyn Audsen's Tier-1 idle sprite, and one isometric meadow-grass floor tile in day and night modes. See `shot-list.md`.

## Defaults (still changeable)

- **Facings.** 4 isometric directions: `se`, `sw`, `ne`, `nw`. These follow the four grid axes. An 8-facing set (adding screen-cardinal `n`, `s`, `e`, `w`) is a later upgrade, not part of the first set.
- **Catalogue facing.** `se` is the default hero angle for stills, reviews, and the first frame of a sheet.
- **Idle.** 4 frames, 200 ms each (5 fps), looping. Frame `00` is the rest pose. Motion is a 1-pixel breathing or cloak sway; the silhouette must stay stable.
- **Character pivot.** Feet, bottom-centre: `(0.5, 0.0)` in Y-up normalised coordinates, or pixel `(16, 0)` from the bottom-left of the 32×32 canvas.
- **Floor-tile pivot.** Centre of the diamond: `(0.5, 0.5)` in Y-up normalised coordinates, or pixel `(16, 8)` from the bottom-left of the 32×16 canvas.
- **Block / wall pivot.** Centre of the *floor* diamond, not the centre of the tall canvas. On a 1-step 32×32 block that is `(0.5, 0.25)`, or pixel `(16, 8)` from the bottom-left. A floor tile and a block in the same cell then share a world position.
- **Block height.** One height step is **16 px**. A 1-step cube or wall uses a 32×32 canvas: a 32×16 floor diamond plus 16 px of volume. A wall of `n` steps uses a canvas of 32 × (16 + 16×n).
- **Map-axis mapping (Y-up screen).** Map +X is `se`, screen `(+16, -8)` per cell. Map +Y is `sw`, screen `(-16, -8)` per cell. Map −X is `nw`, `(−16, +8)`. Map −Y is `ne`, `(+16, +8)`.
- **Pixels per unit.** **1** in the Bevy 0.20.1 renderer (`varif-game/crates/varif-bevy/src/render/iso.rs`): one world unit equals one art pixel, so a 32×16 floor diamond is 32 world units wide and 16 tall, one height step is 16 world units, and a 32×32 character is 32×32 world units (two tile-heights tall).
- **Atlas origin.** `y_up`, as in the style guide. Photoshop and Aseprite are Y-down; flip Y when exporting metadata, not when the engine reads it.
- **Night grass recipe.** A night floor tile may use the core set plus the darker steps of the daylight grass ramp (Grass Shade, Grass Mid) and void. It must not use Day sky blue, Grass Sun, or Lime Pale, and must not paint Blood red sky on the ground.

## Floor tile layout

Canvas: **32×16**, transparent outside the diamond. Author only the diamond; do not leave stray pixels in the corners.

Vertices, in Photoshop / editor space (Y-down, origin top-left):

- North: `(15–16, 0)` (2 px wide)
- East: `(30, 7–8)`
- South: `(15–16, 15)` (2 px wide)
- West: `(1, 7–8)`

The same vertices in atlas space (Y-up, origin bottom-left):

- North: `(15–16, 15)` (2 px wide)
- East: `(30, 7–8)`
- South: `(15–16, 0)` (2 px wide)
- West: `(1, 7–8)`

The edges follow an exact 2:1 stairstep: two horizontal pixels for each vertical pixel (`|2x + 1 - 32|·16 + |2y + 1 - 16|·32 ≤ 512`, matching `varif-game/crates/varif-bevy/src/render/town.rs`). Row 0 covers `x = 15..16` (2 px), width grows by 4 px per row (`2, 6, 10, 14, 18, 22, 26, 30`) to `x = 1..30` on rows 7 and 8, and mirrors back down to `x = 15..16` on row 15 (256 opaque pixels total). Fill is opaque palette colour; the four corners of the canvas stay fully transparent so adjacent tiles offset by `(±16, ±8)` mesh with zero overlap and zero gaps.

## Block and wall tiles

A block is a floor diamond with volume stacked above it.

- **1-step block (default cube / low wall).** 32×32 canvas. The floor diamond occupies the bottom 16 px (Y-up `y = 0..15`). The top face is a second 32×16 diamond whose south tip sits 16 px above the floor south tip. The two side faces fill the gap. Height of the volume is one tile-height (16 px).
- **Taller walls.** Canvas width stays 32. Canvas height is `16 + 16n` for `n` height steps (2-step = 32×48, 3-step = 32×64). The floor diamond remains in the bottom 16 px, and the pivot stays at that diamond's centre.
- **Depth sort.** Sort by the floor-diamond pivot (cell position), then by height if two volumes share a cell. Do not sort from the top of the sprite, or a tall wall will pop in front of a character standing south of it.

This first shot list does not include a block tile; the rule is here so later wall and keep art uses the same grid.

## Character canvas

- Canvas: **32×32**, transparent padding around the figure.
- **Production path:** 32×32 characters are **hand-redrawn from generated references** (128×128 and 64×64 keyed, palette-snapped references produced by `varif-art/tools/art_gen.py`, alongside a 32×32 preview). Floor tiles and props use the automated post-processing pipeline (`dominant` downscale by default on diamond floor tiles with ramp constraints and low-colour / off-ramp warnings).
- The figure may occupy most of the box, but the feet sit on the bottom edge, centred horizontally. Hair, helm, or a raised weapon may reach the top row; they must not be cropped.
- Placing the character at a cell's world position (the floor-diamond centre) puts the feet on the ground in the middle of that tile.
- Tier 1 draws the full close-LOD treatment from the style guide: cloth folds, gold trim, weapon if any, hair or helm, and the eyes. Kaenyn Audsen, from the named concept painting, is a red-blood with fair skin, ice-blue natural eyes (not inverted), gold-ornamented armour, and a red paludamentum. Audsen Line colour tendency is maroon and gold — Cloth reds and the gold metal ramp, from the core set.
- A later 16×16 tactical LOD, if cut, is a separate asset with its own name and atlas entry, not a filtered shrink of the 32×32.

## Facings and idle

**Default: 4 facings.** Draw `se`, `sw`, `ne`, and `nw`. `se` is the default catalogue facing.

Each facing of the idle cycle is 4 frames:

| Frame | Role | Duration (default) |
| --- | --- | --- |
| `00` | Rest pose | 200 ms |
| `01` | Anticipation (1 px cloak or chest) | 200 ms |
| `02` | Peak of the breath or sway | 200 ms |
| `03` | Return | 200 ms |

Loop `00–03`. The same duration applies to every facing. Walk, attack, and other actions are not in the first set; when they arrive they reuse this facing set, pivot, and frame padding (`00`, `01`, …).

## Wraith dissolve

Mahni (plain wraiths) and other spirit sprites use a one-shot **`dissolve`** animation when they withdraw at dawn. The **simulation owns the timing**: it raises its dawn event and starts the clip; the art never decides when dissolve fires. How long the game-time dawn window lasts (for example a proposed 30 minutes of game time) is a **simulation-side open question** and is out of scope for this art spec — only the authored frame count and per-frame duration matter here.

| Token | Frames | Duration | Loop | Trigger |
| --- | --- | --- | --- | --- |
| `dissolve` | **8** (`00`–`07`) | **100 ms** each (**0.8 s** total) | once | simulation dawn / withdraw event |

**Frame roles.**

| Frames | Role |
| --- | --- |
| `00`–`03` | Step the body down its material ramp toward black (Void Ink / Warm Black / Lace Black). Keep the silhouette readable; do not invent off-palette greys. |
| `04`–`07` | Break the form apart into scattered pixels (gaps open, clusters drift apart) until the sprite is gone or empty. |

**Alpha.** Casimir allowed **true / partial alpha** for wraiths and effects (3 Dec 2026). Dissolve (and other wraith fades) may use the permitted alpha steps from the asset pipeline — **25%, 50%, 75%, 100%**, plus fully clear — not dither-as-a-substitute-for-fade. Ordinary characters, tiles, and props stay binary alpha (fully clear or fully opaque); their softness is selective outline and sparse dither, not extra alpha. Indexed delivery with an 8-bit alpha / tRNS table still applies; every opaque RGB sample must remain on-palette.

**Naming / packer.** Action token `dissolve`. Example: `mob_mahni_dissolve_se_00_t1.png`. See `naming-convention.md` and `atlas_pack.py`.

## Horses, wagons, and caravans

Multi-tile mounts and vehicles (defaults; changeable before a first atlas cut). Same 4 facings (`se`, `sw`, `ne`, `nw`), catalogue `se`, and the same optional production mirrors as characters (`sw` ← horizontal flip of `se`, `ne` ← flip of `nw` via `art_gen.py` `mirror_facings` — regenerate keepers when key light or handedness must stay correct). Shadows are painted into the sprite with the same hue-shifted shading as characters; do not ship a separate shadow layer.

### Iso footprint pixel sizes

A footprint of **W×H map cells** (W along the facing axis, H along the perpendicular map axis) has a screen-space AABB of:

- **width** = `16 × (W + H)` px  
- **height** = `8 × (W + H)` px  

| Footprint (cells) | AABB (px) | Notes |
| --- | --- | --- |
| 1×1 | **32×16** | One floor diamond (confirmed tile). |
| 1×2 or 2×1 | **48×24** | Horse along facing, or unhitched wagon. |
| 3×1 or 1×3 | **64×32** | Caravan (wagon + two-horse team). |
| 2×2 | **64×32** | Square yard; same AABB maths as 3×1. |

Artists: author only inside the canvas; the footprint AABB is the ground-plane diamond union the sprite must cover for depth-sort and placement. Place that AABB flush with the **bottom** of the canvas (Y-up `y = 0`), centred horizontally when canvas width equals AABB width.

### Canvases, pivots, and animations

| Asset | Category | Canvas | Footprint | Footprint AABB | Pivot (Y-up) | `pivot_px` | Animations (per facing) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Riderless horse | `mob` | **48×48** | 1×2 along facing | 48×24 | `(0.5, 0.25)` | `(24, 12)` | idle 4 × 200 ms; walk 6; trot or gallop 6 |
| Horse and rider | `mob` | **48×48** | 1×2 along facing | 48×24 | `(0.5, 0.25)` | `(24, 12)` | same; **rider drawn on the same sprite** (no separate layer) |
| Wagon (unhitched) | `prop` | **48×48** | 2×1 | 48×24 | `(0.5, 0.25)` | `(24, 12)` | idle 2 × 200 ms (still-leaning); facing required |
| Caravan (wagon + two-horse team) | `prop` | **64×64** | 3×1 including the team | 64×32 | `(0.5, 0.25)` | `(32, 16)` | idle 2 × 200 ms; move 4 × 200 ms |

Pivot is the **centre of the footprint AABB on the ground plane**, not character feet at the bottom edge. That matches the block-tile rule (floor-diamond centre) scaled to a multi-cell footprint. With canvas height = `2 ×` AABB height, normalised pivot Y is always `0.25`.

**Vertical budget.** Above the north tip of the footprint AABB there are **24 px** on a 48×48 canvas and **32 px** on a 64×64 canvas. Horse-and-rider must stay inside that 24 px headroom (compact silhouette; the style guide already requires a clear rider mass at Tier 2–3). Do not raise the canvas until a production pass proves the budget fails — keep one size for riderless and ridden.

**Long trains.** Build from multiple `prop_caravan_*` sprites placed on consecutive cells, not one oversized canvas.

**Atlas / packer.** `varif-art/tools/atlas_pack.py` accepts these canvases as ordinary PNGs. Put `"footprint": [W, H]` (and optional `"kind": "mount"` / `"vehicle"`) in the art_gen sidecar so the packer writes the footprint-centre pivot; without it, grounded categories default to feet `(0.5, 0.0)`. Action tokens include `trot`, `gallop`, and `move`. Filenames: see `naming-convention.md`. Shot rows: see `shot-list.md`.

## Outline and light

Taken from the style guide; repeated here so a sprite sheet can be drawn from this document alone.

- **Key light, production default:** upper-left, about 10–11 o'clock, 30–45° elevation. Tile bevels and face planes stay consistent across the atlas. Note any exception on the asset (a west-facing cliff at dusk, a shrine lit from a right-hand fire).
- **Iso cubes follow that light.** Top face lit; screen-left face mid-lit; screen-right face in shade. Sun clicks stay small and hard (Grass Sun, Highlight Gold), never a wash.
- **Hue-shifted shading.** Shadows are not a greyer mid. Day foliage shade is Grass Shade or Forest Shade. Night shade goes cool (Cliff Teal, Void Ink). Flesh shade is Skin Shade. A mid that cannot reach its shade in three steps or fewer needs a ramp review, not a new colour.
- **Selective outline.** Close-tier characters may use a cluster outline in Warm Black or Lace Black, or a shade from the same material, not a cartoon ring of Void Ink around every form. Terrain uses outlines only at a cliff break or a tile lip that must read at Tactical zoom. Tokens and banners may use a one-pixel dark rim so they survive the phone floor.
- **Silhouette first.** Read the character in one-bit before spending the gold trim.
- **Nearest neighbour only.** No anti-aliased edges. Integer scale at rest. Ordinary sprites use binary alpha; **wraiths and allowed effects** may use the stepped true-alpha set above ([Wraith dissolve](#wraith-dissolve)), not soft anti-aliased fringes.

## Palette subsets

Locked set: palette v2.3, 99 colours (42 core, 52 day, 5 night; cap 100), in `palette-v2.3.hex`, `palette-v2.3.gpl`, and `palette-v2.3.json`. Per the art director's ruling, the palette's minimum-distance target of **ΔE 8** is measured in **CIEDE2000**. Do not add a colour without a ramp review. Every finished sprite or tile must have **0 off-palette pixels**.

| Asset kind | Subset | Notes |
| --- | --- | --- |
| Characters, armour, cloth, caste skin, eyes | **Core / shared** (42) | Available in every lighting mode. Daylight does not recolour caste skin into landscape ramps. |
| Day floor and biome tiles | **Core + daylight / landscape** (42 + 52) | Meadow grass uses Grass Shade / Mid / Lit / Sun. **Basin Green** (`#2D4C19`, `#4F681E`, `#74852C`, `#929B2E`, day-only) is for river basins and wet lowland grass only; dry Shentz steppe stays on straw and golden grass. Do not paint a day valley in the Blood red sky. |
| Night floor tiles | **Core + darker biome steps** (see default recipe above) | Low-key. No Day sky blue, no Grass Sun, no Lime Pale, no Basin Green, no Blood red sky on the ground. Far land, if it appears, goes to Void Ink, Cliff Teal, Charcoal, or Ember Void. |
| Night sky layer | **Core + night / celestia** (42 + 5) | Blood red sky only for the heavens. Default stars are Signal Red and Star Red. Do not fill a night sky with Zenith Blue. |

Change log: **8 Dec 2026, Casimir: Basin Green ramp from northern Shentz river-basin reference** (palette v2.3: 99 colours = 42/52/5, cap 100; Basin Green for river basins and wet lowland grass only; ΔE 8 minimum-distance target measured in CIEDE2000).

Pick one lighting mode per scene. The style guide's four modes are Day, Golden hour, Overcast, and Night under the red stars. The first grass tile ships a **day** and a **night** pass only. Golden hour and overcast remain future mode tokens.

## Atlas metadata

Pivots and rects live in a script-friendly JSON atlas, not only inside an editor binary. The shape extends the example in the style guide. It is a recommended format, not a frozen schema. Do not pack engine-specific material data into this file.

Common rules, either engine: point / nearest filtering; no texture compression on sprites or tiles; no interpolated mipmaps for pixel sheets; at-rest camera zoom is an integer scale.

```json
{
  "name": "varif-tier1",
  "texture": "varif-tier1.png",
  "filter": "nearest",
  "origin": "y_up",
  "tile_size": [32, 16],
  "ppu": 1,
  "sprites": [
    {
      "id": "char_kaenyn_audsen_idle_se_00_t1",
      "rect": [0, 0, 32, 32],
      "pivot": [0.5, 0.0],
      "tier": 1,
      "category": "char",
      "subject": "kaenyn",
      "variant": "audsen",
      "action": "idle",
      "dir": "se",
      "frame": 0,
      "duration_ms": 200,
      "line": "Audsen",
      "caste": "red-blood",
      "palette": "core"
    },
    {
      "id": "tile_grass_meadow_00_day_t1",
      "rect": [0, 32, 32, 16],
      "pivot": [0.5, 0.5],
      "pivot_px": [16, 8],
      "tier": 1,
      "category": "tile",
      "subject": "grass",
      "variant": "meadow",
      "frame": 0,
      "mode": "day",
      "kind": "floor",
      "height_steps": 0,
      "palette": "core+daylight"
    }
  ]
}
```

`rect` is `[x, y, w, h]` in texture pixels, with `y` measured from the origin declared in `origin`. `pivot` is normalised `(x, y)` from the bottom-left in Y-up space. `pivot_px` is optional and is the same point in pixels, useful for tall block canvases where the normalised Y is not 0.5.

A 1-step block would set `"kind": "block"`, `"height_steps": 1`, `"pivot": [0.5, 0.25]`, and `"pivot_px": [16, 8]`. Tokens and banners are further sprites with `"tier": 3` or `"tier": 4`.

**Bevy 0.20.1.** Nearest sampling (`ImagePlugin::default_nearest()` or an equivalent sampler). Bevy 2D is Y-up with 1 world unit = 1 art pixel (`ppu: 1`, matching `varif-game/crates/varif-bevy/src/render/iso.rs`); this JSON is already in Y-up. Bevy's `TextureAtlasLayout` URects are Y-down (top-left origin): when packing with `varif-art/tools/atlas_pack.py`, use the emitted `bevy_layouts` / `rect_y_down` fields rather than converting from Y-up `rect` by hand. `y_up = page_h - y_down - h`.

**Packer defaults (`atlas_pack.py`).** Max page 1024² (power of two), 1 px shared padding between sprites, optional 1 px edge extrude for tiles (UV bleed), shelf packer, nearest filter, idle `duration_ms` 200.

File ids in the atlas must match the names in `naming-convention.md`.
