# varif-art tools

[[apokruphos-documents-hub]]

Checks and fixes for the asset pipeline's Layer 3 (Validation). See the Notion page
*Asset Design Pipeline — Groundwork*. Python 3.9+. PNG needs nothing installed;
JPEG needs Pillow (`pip install pillow`).

## Palette checker

```sh
# from the repo root
python varif-art/tools/palette_check.py check varif-art            # every named asset under a folder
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
`varif-art/style`; pass `--palette FILE` to choose. To produce the compact JSON
when a new palette version lands:

```sh
python varif-art/tools/palette_check.py export varif-art/style/palette-v2.2.hex
```

That writes `palette-v2.2.json` next to it, and the checker picks it up with no
code change.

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

## Tests

```sh
python -m unittest discover varif-art/tools
```

CI runs the tests and the checker on `varif-art` (`.github/workflows/art.yml`).
