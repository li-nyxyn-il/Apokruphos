# Smooth latitude from the map

Decided by Casimir (Project Board, "Varif's axial tilt and region latitudes
for the sun"): latitude is smooth, by each place's position on the map, not
one value per region. Scale (16 Dec): Danon at 33°N, 1° per about 111 km.
Source (16 Dec): "Read the map file", so `map_layout.ron` is the one source
of place positions.

## What changes

- `sun.rs`: `LATITUDE_REFERENCE` ("danon"), `LATITUDE_REFERENCE_MDEG`
  (33,000), `METRES_PER_DEGREE` (111,000), `METRES_PER_MAP_CELL` (744 cells
  of 2 m), and `latitude_at_map_y(y, reference_y)`, integer only. Rows grow
  south. Sthepenhall comes out about 33.6°N, Yhlgrym 35.5°N, Atzhaim 37.0°N,
  and the north of the Neck (Ptianhyiv) about 45.9°N, about Minneapolis.
- `World::map_positions` (not saved) and `World::set_map_layout`.
  `party_latitude` uses the party's place's row, or on a road the row part
  way from one end to the other by the distance walked. With no positions
  (or no Danon on the map) each region's own latitude stands, as before, so
  every existing fixture and golden test is unchanged.
- Front ends set it: the Bevy game from `GameLayout` whenever the layout or
  the world changes (so a loaded save and an edited layout both follow); the
  CLI from `map_layout.ron` beside the data.
- `layout.rs` header: the sun now reads the file's positions.

## Tests

- `tests/sun.rs`: Danon is 33°N; Yhlgrym is exactly 188 map rows north of
  it; Atzhaim is further north; halfway along their road is halfway
  between; with no positions the region's latitude stands. Runs on wasm32
  with the rest of the file.
- The Bevy "Sthepenhall to Atzhaim matches the CLI" test gives its CLI world
  the same layout, as the CLI binary now does.
