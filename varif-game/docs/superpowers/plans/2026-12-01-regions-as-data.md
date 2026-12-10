# Step 3: regions are data

[[apokruphos-documents-hub]]

Roadmap step 3 of "Implementation roadmap" in the Notion page "Apokruphos: Playable World Space in Bevy (Design)", section 10. Decided by Casimir, 1 Dec 2026: regions should not be a closed list.

## Spec

- The `Region` enum is gone. A region is data: `Region { key: RegionId, name, notes }`, modelled on factions.
- `RegionId` is saved as its key and also loads the four old enum names (`Aphlora`, `Maphlia`, `Shentzlia`, `Ptormia`), so older data and saves keep loading.
- `data/world/regions.ron` is a sixth joined part of the world folder (start, regions, places, roads, cast, dialogue). `world_text!` takes six arguments.
- `WorldFile.regions` and `World.regions` default to the four Pynumbra (`legacy_regions`) when absent, so a world file or an old save with no list still loads.
- Checks: region keys are unique and use lower-case letters, digits, `_` and `-` (the faction key rule); every region has a name; every place's region is in the list.
- Places name their region by key in `places.ron` (`region: "shentzlia"`). `World::region` and `World::region_name_of` look regions up; the window shows the region's name.

## Tests (`tests/regions.rs`)

The four load from the file in order; a fifth region added to the data loads and a place can be in it; unknown, duplicate, badly keyed and nameless regions are refused; a world file with no regions gets the four; the old names still load; a new place takes the region of where the party stands.

## Done when

`cargo test --workspace --locked` passes and `cargo build --workspace` has no warnings.
