# varif-art tools

[[apokruphos-documents-hub]]

Tools for the Apokruphos art pipeline: Layer 3 validation and palette fixing
(`palette_check.py`), Layer 2 Grok Imagine generation and post-processing
(`art_gen.py`), Bevy atlas packing (`atlas_pack.py`), and putting finished 3D
models into the game (`import_model.py`). See the Notion page
*Asset Design Pipeline — Groundwork*. Requires Python 3.9+ (`art_gen.py`
requires Python 3.11+ for stdlib `tomllib`). PNG works with the standard
library alone; JPEG or WebP input requires Pillow (`pip install pillow`).

## Palette checker

```sh
# from the repo root
python varif-art/tools/palette_check.py check varif-art            # every named asset under a folder, but for preview/
python varif-art/tools/palette_check.py check path/to/sprite.png   # one file (always checked, named or not)
python varif-art/tools/palette_check.py check --json varif-art     # machine-readable report
```

**Rule.** Every pixel that is not fully clear must be an exact palette colour.
No tolerance: indexed colour, dither none (style guide, "Indexed colour against
the palette"). Semi-transparent pixels are checked on their RGB; the alpha-step
rule is a separate check, not built yet.

**What a failure shows.** Each off-palette colour, how many pixels use it, up to
five pixel coordinates (x, y from the top left), and the nearest palette swatch by
OKLab distance, the space the palette was measured in. The text report lists 10
colours per file (`--max-colours N`); `--json` lists all of them.

**Which files.** A folder scan checks only PNGs whose name starts with a
naming-convention category (`char_`, `tile_`, `token_`, `banner_`, `sky_`,
`prop_`, `ui_`, `item_`, plus `mob_` and `flora_` from the Fauna and Flora
pages). Previews, reference paintings and swatch sheets are skipped. Use
`--all` to check every PNG.

**Mode warnings.** The filename's mode token limits which palette modes it may
use: no token or `core` means core only; `day`, `golden` and `overcast` mean
core + day; `night` means core + night + day (night floors may use the darker
daylight steps, see `sprite-tile-spec.md`). This is a **warning** by default,
because the committed Niaviopti items have no mode token but use Sunset Mid
(a day colour). Add `--strict-mode` to make it a failure once that rule is settled.

**Exit codes.** 0 all pass, 1 a file fails, 2 a file can't be read or a usage error.

**Palette file.** By default it uses the newest `palette-v*.json` (or `.hex`) in
`varif-art/style` (currently **v2.5**, 102 colours); pass `--palette FILE` or
`--palette-version 2.2` to choose an earlier version. To produce the compact JSON
when a new palette version lands:

```sh
python varif-art/tools/palette_check.py export varif-art/style/palette-v2.3.hex
```

That writes `palette-v2.3.json` next to it, and the checker picks it up with no
code change.

## Model importer

```sh
python varif-art/tools/import_model.py item_niaviopti             # a model the game already lists
python varif-art/tools/import_model.py prop_well --kind Prop      # a new one: HeldItem, Prop or Building
```

Finds `<key>.glb` under `varif-art/models/`, checks it in Blender (scale,
palette colours, texel size, no leftover moves or turns), and copies it to
`varif-game/assets/models/` only if it passes. A new model is added to
`varif-game/data/render/models.ron`. If Blender is not found, put the path of
its program in the `BLENDER` environment variable.

## Palette fixer

Swaps every off-palette colour for its nearest palette colour (OKLab distance)
and writes the result. Alpha is kept as it is; on-palette pixels are never touched.

```sh
python varif-art/tools/palette_check.py fix --dry-run sprite.png           # show what would change
python varif-art/tools/palette_check.py fix --out fixed/ varif-art/items   # write fixed copies
python varif-art/tools/palette_check.py fix --in-place sprite.png          # overwrite the original
```

You must pick one of `--dry-run`, `--out` or `--in-place`, so nothing is
overwritten by accident. `--out` keeps the subfolders of any folder you pass.
Files that are already clean are not rewritten.

## The game's palette (`palette_fixture.py`)

The 3D view loads palette v2.5 in Rust (`varif-game/crates/varif-bevy/src/render/palette.rs`)
and must pick the same nearest colour as `palette_check.py`. Its test checks
867 sample colours against the picks this script writes with the checker's own
`nearest`. After any change to the palette, run it and commit what it writes:

```sh
python varif-art/tools/palette_fixture.py
```

The Art checks workflow fails when the sample set is out of date.

**Use it as a first pass, not a replacement for review.** Nearest-colour snapping
can collapse a ramp: two neighbouring off-palette shades can land on the same
swatch, and a shade far from any swatch can jump to a different hue. The report
lists every swap with its distance and flags any over 0.05 as "large shift,
eyeball it". To keep large shifts out:

- `--max-delta 0.03` leaves any colour farther than that alone and reports it
  as "kept". The exit code is 1 when anything was kept, so you can repaint those
  by hand.
- `--respect-mode` only matches to colours the filename's mode token allows (core
  only for no token), so a core-only sprite never picks up a day or night colour.

**Output format.** Indexed colour with a tRNS alpha table (the delivery format)
when the image has 256 or fewer colour+alpha pairs; otherwise 8-bit RGBA. Fully
clear pixels are normalised to one transparent entry. Colour-profile chunks
(iCCP, gAMA) and metadata are dropped, so viewers show the exact palette values.
Writes are atomic: a crash never leaves half a file.

**JPEG.** `check` and `fix` both read `.jpg` / `.jpeg` (any letter case; the
format is detected from the file's bytes, not its name). JPEG is lossy, so:

- `check` almost always fails a JPEG and adds a warning saying so.
- `fix` always writes a **PNG** with the same name, because re-saving as JPEG
  would put off-palette colours straight back. `--in-place` leaves the JPEG where
  it is and writes `name.png` next to it; it refuses if `name.png` already exists.
- JPEG has no transparency, so a sprite's clear background comes back as an
  opaque colour.
- Expect a rough result on small pixel art. In a test, a 64×64 sprite saved as
  a quality-90 JPEG and then fixed came back fully on-palette, but only 55% of its
  pixels returned to their original colour; compression smears edges, and those
  pixels snap to neighbouring swatches. Fine for references and concept paintings;
  for sprites, go back to the PNG source if there is one.

**PNG support.** All PNG colour types and bit depths, including indexed colour
with a tRNS alpha table (the delivery format). Interlaced PNGs are refused: export
without interlacing.

## AI image generator (`art_gen.py`)

Drives xAI's Grok Imagine image generation API from a TOML prompt sheet, saves
raw outputs with reproducibility sidecars, post-processes candidates onto the
locked v2.5 palette (pass `--palette-version 2.3` or `--palette FILE`, or set `palette_version` in `[defaults]`, to use an earlier one), and runs `palette_check.py` before writing accepted
candidates to a review folder. It never writes into `varif-game/assets/sprites/`;
humans inspect the review folder and promote keepers.

Requires Python 3.11+ (uses stdlib `tomllib` and `urllib`). PNG post-processing
needs nothing installed; decoding JPEG or WebP responses from the API requires
Pillow (`pip install pillow`).

### Setup (`XAI_API_KEY`)

The tool reads your API key **only** from the `XAI_API_KEY` environment variable
(never from CLI flags, config files, or the repo) and never logs or writes it to
sidecar files.

```sh
export XAI_API_KEY="xai-..."   # bash / zsh
# PowerShell:  $env:XAI_API_KEY = "xai-..."
```

### API details & seed support

- **Endpoint:** `POST https://api.x.ai/v1/images/generations`
- **Default model:** `grok-imagine-image-2.0` (standard tier `grok-imagine-image` is also supported via `--model`)
- **Supported parameters:** `model`, `prompt`, `n` (1–10 per request; larger `--variants` counts are batched automatically), `aspect_ratio` (`1:1`, `2:1`, `16:9`, `auto`, etc.), `resolution` (`1k`, `1.5k`, `2k`), `quality` (`low`, `medium`, `auto`; `grok-imagine-image-2.0` only), `response_format` (`b64_json` default, or `url`).
- **Fixed seeds are NOT supported:** xAI's `/v1/images/generations` REST API does not accept a `seed` parameter, so identical prompts cannot be deterministically regenerated. Every raw output still gets a sidecar JSON recording `"seed": null`, `"seed_supported": false`, the exact assembled prompt, `revised_prompt` (if returned), model, and request parameters.
- **Negatives:** xAI's REST schema has no separate `negative_prompt` field, so negatives from `[style]` and `[shots.<SL-ID>]` are deduplicated and appended to the prompt as `Avoid: ...`.

### Prompt sheet format

See `varif-art/tools/prompts.example.toml` for a commented placeholder sheet
covering `SL-001` (Kaenyn Audsen idle, 4 facings × 4 frames, 32×32) and
`SL-002` (meadow grass floor tile, day and night, 32×16).

- `[styles.<name>]`: named style blocks (e.g. `[styles.core]`, `[styles.day]`, `[styles.night]`), each with a `block` string and optional `negatives` list. Shots and variations list which blocks to compose (`styles = ["core"]`, `styles = ["core", "day"]`, `styles = ["core", "night"]`). A single legacy `[style]` block also remains supported for backward compatibility.
- `[defaults]`: default `model`, `resolution`, `quality`, `response_format`, `variants`, plus post-processing defaults `chroma_key` (default `"#FF00FF"`), `chroma_key_mode` (`"corners"` default, or `"exact"`), `chroma_key_tolerance` (default `60`), `chroma_key_despill` (default `true`), and `margin` (`[top, right, bottom, left]`, default `[1, 1, 0, 1]`).
- `[shots.<SL-ID>]`: `subject`, `canvas = [W, H]`, `styles`, `palette_mode`, `aspect_ratio`, optional `diamond_mask = true` (fits opaque content to the full 32×16 tile canvas before clipping to the 2:1 isometric floor diamond), optional `mirror_facings = { sw = "se", ne = "nw" }` (or per-variation `mirror_of = "se"`) to horizontally flip processed source facings with no extra API call, optional `chroma_key` / `chroma_key_mode` / `chroma_key_tolerance` / `margin` overrides, optional `negatives`, and optional variations as a `[shots.<SL-ID>.variations]` axis table (Cartesian product), `[[shots.<SL-ID>.variations]]` array of variation tables (supporting per-variation `mode`, `styles`, `slug`, `subject` override, `mirror_of`, `negatives`), or list of strings. Variations without an explicit `slug` use the first token of each axis value (e.g. `facing-se`).

### Post-processing pipeline

**Role by asset kind.** **32×32 characters are hand-redrawn from generated references**: for `category = "char"` shots, `art_gen.py` saves keyed, content-fit, palette-snapped reference PNGs at `128×128` and `64×64` (`{stem}_ref_128x128.png`, `{stem}_ref_64x64.png`) alongside the 32×32 output (labelled `preview` in the sidecar and report) so an artist can trace clean pixel art. **Tiles and props** use the automated post-processing pipeline, with human acceptance before promotion.

1. **Chroma key & border-only despill.** Default mode `corners` samples the four corners plus edge strips for the median background colour, accepts pixels near that colour or inside the magenta HSV band (H 290°–345°, S ≥ 0.5, V ≥ 0.3), and flood-fills from image borders so interior pinks inside the subject stay intact. Mode `exact` keeps the global RGB-distance check against `chroma_key`. Despill runs only when pixels were actually keyed and only on pixels within 1–2 px of a keyed region. If fewer than 5% of pixels are keyed on a sprite shot — or fewer than 20% on a floor tile — a warning is recorded in the report.
2. **Contrast boost, content fit & downscale.** Both sprites and diamond floor tiles default to `downscale_mode = "dominant"` (opaque source pixels are palette/ramp-snapped first and each target cell picks the most frequent palette colour, tie-breaking toward higher local contrast against neighbouring cells so grass clumps and sprite accents survive). Mode `area` (alpha-weighted area averaging) remains opt-in (`--downscale-mode area`). Sprites default to a mild `contrast_boost` pre-pass (`0.35`); floor tiles default to `0.0` (no contrast boost unless set). Character/object shots crop to the opaque bounding box, preserve aspect ratio inside `margin` (default 1 px top/sides, 0 px bottom), bottom-anchor feet to the bottom row, and centre horizontally; floor tiles fit the bounding box to the full tile canvas before masking.
3. **Binary alpha quantisation, diamond mask, ramp constraints, tile warnings & sprite outline.** Alpha snaps to `0` or `255` (`--alpha-threshold`, default `128`). Floor tiles (`diamond_mask = true`) clip to the standard 2:1 isometric diamond (2 px north/south tips at `x = 15..16`, growing by 4 px per row) and default to `tile_texture = "flat"` (opt in to Bayer 4×4 dithering with `tile_texture = "dither"`). Floor tiles with fewer than `min_tile_colours` distinct colours (default `3`) or > 85% one colour emit a low-colour warning in the report. Shots and variations may declare a `ramp` constraint (e.g. `ramp = ["basin_green", "golden_grass"]` or `ramp = ["night_greens"]`) restricting snapping/dither to those ramps plus core darks; if > 10% (`off_ramp_warn_share`) of opaque pixels fall outside the declared ramp(s) + core darks, a report warning lists the off-ramp colours and pixel counts. Sprites at ≤ 32 px default to `outline = "selective"` (`full` and `off` remain available).
4. **Sidecar-driven `postprocess`, character-only references, mirroring & validation.** `art_gen.py postprocess` reads each raw's adjacent `.json` sidecar for `target_canvas`, `palette_mode`, `diamond_mask`, `outline`, `ramp`, `category`, etc., so mixed sprite/tile batches run without flags (CLI flags still override) and produce **one aggregated report pair** (`report-<ts>.json` and `.md`) per invocation. Reference copies (`128×128`, `64×64`) are generated **only for character shots** (skipped for floor tiles and non-char categories unless explicitly set on that shot); legacy sidecars missing `category` infer `"char"` for 32×32 non-diamond canvases (or via `--sheet` shot-id lookup). Snaps opaque pixels onto the selected palette (default OKLab v2.4; pass `--palette-version 2.3` or `--palette FILE` to override) and validates every candidate with `palette_check.py`. Optional `mirror_of` / `mirror_facings` horizontally flips the processed source PNG with no extra API call, marks outputs `review_only = true` in sidecar and report, and adds a warning that mirroring flips upper-left key light and handedness (regenerate for keepers).
5. **Per-request cost accounting.** Usage and USD cost are recorded once per API request in `report-<ts>.json` and `.md` (with `totals.api_requests` and `totals.total_cost_usd`). Each image sidecar records `request_id`, `request_cost`, and `cost_share_usd` (`request_cost / batch_size`) so summing sidecars never double-counts.

### Usage

```sh
# Inspect expanded variations and assembled prompts (no key needed)
python varif-art/tools/art_gen.py list varif-art/tools/prompts.example.toml

# Dry run: print API payloads and planned filenames without calling xAI (no key needed)
python varif-art/tools/art_gen.py generate varif-art/tools/prompts.example.toml --sl SL-001 --variants 2 --dry-run

# Generate SL-002 (day and night meadow grass tiles), 2 variants each
python varif-art/tools/art_gen.py generate varif-art/tools/prompts.example.toml --sl SL-002 --variants 2

# Filter to a single facing/frame variation
python varif-art/tools/art_gen.py generate varif-art/tools/prompts.example.toml --sl SL-001 --variation facing-se_frame-00 --variants 2

# Re-run post-processing on existing raw images without calling the API
python varif-art/tools/art_gen.py postprocess varif-art/generated/raw --canvas 32x32 --palette-mode core
```

### Outputs

Both default output folders live under `varif-art/generated/` (gitignored):

- `varif-art/generated/raw/` — raw API outputs named `{SL-ID}_{variation}_v{NN}_{YYYYMMDDTHHMMSSZ}.{ext}` (including bare `day`/`night` mode tokens when present, e.g. `SL-002_day_v01_<ts>.jpg`) plus a matching `.json` sidecar.
- `varif-art/generated/review/` — accepted candidates named with mode tokens so `palette_check.py` infers lighting modes cleanly (e.g. `SL-002_day_v01_<ts>.png`), alongside per-run timestamped reports `report-<YYYYMMDDTHHMMSSZ>.md` and `report-<YYYYMMDDTHHMMSSZ>.json` (so earlier runs are never overwritten). Failed images are omitted from the review folder and logged as `FAIL` in the report.

## Atlas packer (`atlas_pack.py`)

Packs approved PNG sprites and tiles into deterministic power-of-two atlas pages
plus companion JSON matching `varif-art/style/sprite-tile-spec.md`. Stdlib +
`palette_check.py` only (no Pillow required for PNGs).

```sh
# Pack a folder of named assets into one atlas (or multi-page if they overflow)
python varif-art/tools/atlas_pack.py varif-art/generated/review \
  --out dist/atlases --name varif_char_t1 --report

# Tile sheet with 1 px edge extrusion (UV bleed guard; tiles only unless --extrude-all)
python varif-art/tools/atlas_pack.py path/to/tiles \
  --out dist/atlases --name varif_tile_t1 --extrude 1 --max-size 1024
```

**Defaults.** Page size ≤ 1024 (power of two), padding 1 px between sprites
(shared gap), extrude 0, `ppu: 1`, idle frame duration 200 ms. Shelf packing,
sorted by height then id for deterministic layouts. Skips `preview/` folders and
hidden paths. Oversized sprites (with padding/extrude) error instead of
downscaling.

**Outputs.** `{name}.png` (or `{name}_p00.png`, `_p01.png`, … for multi-page)
and `{name}.json`. The JSON keeps Y-up `rect` / `pivot` for the shared atlas
schema, plus `rect_y_down` and `bevy_layouts` (Bevy 0.20.1 `TextureAtlasLayout`
URects, which are Y-down). Animation groups and per-asset footprint stats are
included for biome sheet sizing.

**Verification.** After packing, the tool checks that no opaque colour appears
that was not in a source sprite, then runs `palette_check.py` on each page
(skip with `--no-palette-check`). Exit 0 on success, 1 on palette failure, 2 on
usage / packing errors.

**Pivots.** Characters / grounded props: feet `[0.5, 0.0]`. Floor tiles: diamond
centre `[0.5, 0.5]`. 1-step blocks: floor-diamond `[0.5, 0.25]` with
`pivot_px`. Sidecar JSON from `art_gen.py` can override pivots and supply
`duration_ms`, `line`, and `caste`.

## Tests

```sh
python -m unittest discover varif-art/tools -v
```

CI runs the tests and the checker on `varif-art` (`.github/workflows/art.yml`).
