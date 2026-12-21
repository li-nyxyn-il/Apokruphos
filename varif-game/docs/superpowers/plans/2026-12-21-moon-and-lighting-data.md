# Lighting A1: the moon and the lighting data

Track A, step A1 of the implementation plan of 21 Dec 2026. Spec: Lighting
System Spec (Draft), sections B7 and B7.1.

**Done when:** the core places the moon the same way natively and on wasm32,
and `check-data` refuses a lighting file with a missing key or a bad colour.
Nothing in the view reads either yet; that is step A3.

## Design

- `varif-core/src/moon.rs`: `moon_at(time, latitude) -> Moon { azimuth_mdeg,
  elevation_mdeg, phase_permille }`, integer only.
  - The moon keeps to the sun's yearly path, ahead of the sun by its phase.
    New is beside the sun and full is opposite it.
  - It shares the sun's own placing: `sun.rs`'s private `Sky` becomes
    `OnTheDome`, for any body on that path. The sun's pinned digest is
    unchanged.
- `varif-core/src/lighting.rs`: `parse_lighting(text) -> LightingFile`, format
  2, five keys chosen by the sun's height and the side of noon.
- `data/render/lighting/default.ron`: the first values.
- `check-data` reads every file in `data/render/lighting/`.

## Where the format differs from the spec's sketch

- Every key names its sky's zenith and horizon colours, so any two
  neighbouring keys can be blended. The sketch gave the night key a ramp name.
- Every key gives the camera's exposure. The spec says a key drives it, but
  the sketch had no field for it.
- The stars' and the moon's colours stand beside the keys.
- The moon's cycle isn't in the file. `MOON_CYCLE_DAYS` is the one source.

## Placeholders

- A new moon at the first moment of year 0. The 40-day cycle is settled, and
  ten cycles fill a year, so every year opens on a new moon.
- The moon's path has no tilt of its own, so every new moon passes exactly
  over the sun. Nothing draws eclipses.
- Every brightness, fog density, bloom, exposure and height band in `default.ron`.

## Tests

- `tests/moon.rs` (also on wasm32): full opposite the sun and new beside it to
  within 1°, half moons in the south at sunset and sunrise, the phase repeats
  after 40 days, no jumps, and a pinned digest.
- `tests/lighting.rs`: the default file holds the night Casimir chose, the
  height bands, and each way a file can be broken.
- `check.rs`: broken, misnamed and missing lighting files are errors.
