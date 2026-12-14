# Step 42: the palette in Rust

[[apokruphos-documents-hub]]

Pixel Vista roadmap step 42, phase R (groundwork), the last groundwork step of "Apokruphos Roadmap: Pixel Vista 3D Engine" (approved by Casimir, 14 Dec). It depends on nothing; Casimir said to start it on 14 Dec, after step 41 merged. Spec §3.1: the surface LUT is "a 64³ RGB → palette LUT (a 512² R8 texture), baked from palette-v2.3.json with the same OKLab metric as `palette_check.py`", one per palette mode (day, golden, overcast, night), and materials name "a palette ramp and a base step".

**Done when:** Rust and `palette_check.py` pick the same colour for a fixed sample set.

## Plan

1. **`render::palette` in `varif-bevy`.** Shared by both views, plain data, no GPU work yet (step 46 binds it to the surface pass).
2. **Load the palette.** `palette-v2.3.json` is built in with `include_str!` from `varif-art/style`, the one copy of the file. `Palette::parse` reads it with `serde_json` (already in `Cargo.lock` through Bevy's glTF loader since step 40), works out each colour's OKLab value the way `palette_check.py` does (same constants, `powf` for the cube root), and refuses a file that miscounts, goes over its cap, repeats a colour, or has a ramp that is split up, mixes modes or does not run dark to light.
3. **Nearest colour.** `Palette::nearest(rgb, modes)`: least squared OKLab distance among the colours of the given modes, a tie going to the earlier colour, as Python's `min` does.
4. **The ramp table.** The 34 ramps in file order, each a list of palette indices dark to light (the file already lists every ramp in one run, darkest first). `Palette::shift(index, by)` moves along a ramp and stops at its ends. `RampTable::texture` gives a 5 × 34 RGBA8 texture, one row per ramp, the last step repeated to the longest ramp's 5 and the step count in alpha.
5. **The LUTs.** `LightMode` (day, golden, overcast, night) draws on the colours of `palette_check.py`'s `ALLOWED_MODES`: core and day, with night adding the night colours. `PaletteLut::bake` fills 64³ bins, bin `i` standing for `round(i × 255 / 63)`, and `PaletteLut::texture` lays them out as 512 × 512, 8 × 8 slices of 64 × 64, blue picking the slice.
6. **The sample set.** `varif-art/tools/palette_fixture.py` asks `palette_check.py`'s `Checker.nearest` for 867 colours (an 8-step grid of the RGB cube, the 99 palette colours and 256 from a fixed generator) in the day set, the night set and over every colour, and writes `crates/varif-bevy/tests/data/palette-v2.3-nearest.txt`. The Art checks workflow reruns it and fails if the file changes.

## Guesses (`ASSUMPTION`)

- Golden and overcast draw on the same colours as day, as `palette_check.py` allows today, so their LUTs come out the same as day's. They stay separate tables so a later palette can split them.
- A bin stands for its rounded value, so bin 0 is black and bin 63 white. The LUT is coarser than the palette, so a palette colour need not map to itself through it; surfaces are exact before the LUT, which only catches blends.
- The ramp texture's alpha carries the ramp's step count, for a shader to clamp shifts.
- The palette stays in `varif-bevy`, not `varif-core`: it is drawing data, and the core bans the float maths OKLab needs.

## Tests

`crates/varif-bevy/src/render/palette.rs` (10): the bundled palette is v2.3 with 42 core, 52 day and 5 night colours; Rust picks the same colour as `palette_check.py` for all 867 samples in the day set, the night set and over every colour; every colour is its own nearest; the 34 ramps run dark to light and hold every colour once; a shift moves along a ramp and stops at its ends; the ramp texture has a row per ramp; the bins cover 0 to 255; the day and night LUTs draw only on their own colours and each bin holds its value's nearest colour; the LUT texture is 512 square in 8 × 8 slices; and broken palette files are refused.
