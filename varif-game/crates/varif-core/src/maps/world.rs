//! Reading and checking the world's maps together.

use super::*;

impl WorldMaps {
    /// Reads all three from their bytes and texts, and checks that the two
    /// maps are on the same grid.
    pub fn from_parts(
        height_png: &[u8],
        height_sidecar: &str,
        biome_png: &[u8],
        biome_sidecar: &str,
        table: &str,
    ) -> Result<WorldMaps, MapError> {
        let height = HeightMap::from_png(height_png, height_sidecar)?;
        WorldMaps::with_height(height, biome_png, biome_sidecar, table)
    }

    /// As [`WorldMaps::from_parts`], for a height map already read.
    pub fn with_height(
        height: HeightMap,
        biome_png: &[u8],
        biome_sidecar: &str,
        table: &str,
    ) -> Result<WorldMaps, MapError> {
        let table = BiomeTable::from_text(table)?;
        let biome = BiomeMap::from_png(biome_png, biome_sidecar, &table)?;
        if height.grid != biome.grid {
            return Err(MapError::GridsDiffer {
                height: height.grid,
                biome: biome.grid,
            });
        }
        Ok(WorldMaps {
            height,
            biome,
            table,
            overlay: None,
            edits: TerrainEdits::new(),
            water: Water::default(),
            streams: Streams::default(),
            landforms: Landforms::default(),
        })
    }

    /// These maps with the overlay map in the bytes of `png`, or with none.
    pub fn with_overlay(mut self, png: Option<&[u8]>) -> Result<WorldMaps, MapError> {
        self.overlay = png
            .map(|bytes| OverlayMap::from_png(bytes, self.biome.grid, &self.table))
            .transpose()?;
        Ok(self)
    }

    /// These maps with `edits` on the ground they generate. The edits must
    /// have been read against these maps' biome table.
    pub fn with_edits(mut self, edits: TerrainEdits) -> WorldMaps {
        self.edits = edits;
        self
    }

    /// These maps with the rivers and lakes of a world file on them.
    pub fn with_water(mut self, water: &WaterData) -> WorldMaps {
        self.lay_water(Water::of(water));
        self
    }

    /// Puts other rivers and lakes on the ground.
    pub fn lay_water(&mut self, water: Water) {
        self.water = water;
        // Streams end where they meet a river drawn by hand.
        self.streams = self.streams.afresh();
    }

    /// These maps with the water of a world file, and with streams that keep
    /// off its towns and cross its roads as seldom as they can.
    pub fn with_world(mut self, file: &WorldFile) -> WorldMaps {
        self.streams = self.streams.keeping(KeepClear::of(file));
        self.with_water(&file.water)
    }

    /// These maps with the streams in the bytes of [`STREAMS_FILE`], or with
    /// none.
    pub fn with_streams(mut self, bytes: Option<&[u8]>) -> Result<WorldMaps, MapError> {
        self.streams = bytes
            .map(|bytes| Streams::from_bytes(bytes, self.height.grid))
            .transpose()?
            .unwrap_or_default();
        Ok(self)
    }

    /// These maps with the gorges and buttes of a landforms file on them, or
    /// with none.
    pub fn with_landforms(mut self, text: Option<&str>) -> Result<WorldMaps, MapError> {
        self.landforms = text
            .map(Landforms::from_text)
            .transpose()
            .map_err(|message| MapError::BadLandforms { message })?
            .unwrap_or_default();
        Ok(self)
    }

    /// True when a cell is in a river, a lake, a stream or a pond, and not
    /// only the sea. `least` is as for [`Water::wet`].
    pub fn wet(&self, cell: WorldCell, least: i32) -> bool {
        self.water.wet(cell, least) || self.streams.wet(cell, least, self)
    }

    /// What kind of water a cell of water is ([`crate::chunk::is_water`]).
    /// For views: the rules tell no river from a lake.
    pub fn water_kind(&self, cell: WorldCell) -> WaterKind {
        if crate::chunk::is_sea(cell, self) {
            WaterKind::Sea
        } else if self.water.still(cell) || self.streams.still(cell, self) {
            WaterKind::Lake
        } else {
            WaterKind::River
        }
    }

    /// True when a cell of water that [`WorldMaps::water_kind`] calls a river is
    /// shallow enough to wade.
    pub fn waded(&self, cell: WorldCell) -> bool {
        !self.water.wet(cell, 0) && self.streams.shallow(cell, self)
    }

    /// The ground's height at a cell, in sixteenths of a step, with the water
    /// and its banks: `natural` where there is none near. `laid_back` is how
    /// many cells from the water higher ground is let down to it: [`BANK`],
    /// or a few where cliffs stand by the river.
    ///
    /// [`BANK`]: crate::water::BANK
    pub(crate) fn shape_water(
        &self,
        cell: WorldCell,
        natural: i64,
        least: i32,
        laid_back: i32,
    ) -> i64 {
        let mut banks = Banks::new(laid_back);
        self.water.bank(cell, least, &mut banks);
        self.streams.bank(cell, least, self, &mut banks);
        banks.shape(natural)
    }

    /// Reads the five files of a maps folder, such as `data/world/maps`, and
    /// its overlay map, landforms and streams if it has them.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(dir: &std::path::Path) -> Result<WorldMaps, MapError> {
        let maps = WorldMaps::read_bare(dir)?;
        let path = dir.join(STREAMS_FILE);
        let png =
            (path.exists().then(|| std::fs::read(path)).transpose()).map_err(|e| MapError::Io {
                file: STREAMS_FILE.to_string(),
                message: e.to_string(),
            })?;
        maps.with_streams(png.as_deref())
    }

    /// Reads a maps folder without its streams, to work them out anew.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_bare(dir: &std::path::Path) -> Result<WorldMaps, MapError> {
        let bytes = |name: &str| {
            std::fs::read(dir.join(name)).map_err(|e| MapError::Io {
                file: name.to_string(),
                message: e.to_string(),
            })
        };
        let text = |name: &str| {
            bytes(name).and_then(|b| {
                String::from_utf8(b).map_err(|e| MapError::Io {
                    file: name.to_string(),
                    message: e.to_string(),
                })
            })
        };
        let maybe = |name: &str| match dir.join(name).exists() {
            true => bytes(name).map(Some),
            false => Ok(None),
        };
        WorldMaps::from_parts(
            &bytes(HEIGHT_PNG)?,
            &text(HEIGHT_SIDECAR)?,
            &bytes(BIOME_PNG)?,
            &text(BIOME_SIDECAR)?,
            &text(BIOME_TABLE)?,
        )?
        .with_overlay(maybe(OVERLAY_PNG)?.as_deref())?
        .with_landforms(
            match dir.join(LANDFORMS).exists() {
                true => Some(text(LANDFORMS)?),
                false => None,
            }
            .as_deref(),
        )
    }

    /// The key of the biome at a world cell, or `None` for sea, unpainted
    /// land or a cell the maps do not cover.
    pub fn biome_at(&self, cell: WorldCell) -> Option<&str> {
        let (x, y) = self.biome.grid.pixel_of(cell)?;
        let index = self.biome.biome(x, y)?;
        Some(self.table.biomes[index].key.as_str())
    }

    /// The painted height at a world cell's map pixel, in metres above sea
    /// level, or `None` outside the maps. No blending between pixels: the
    /// chunk generator's [`crate::chunk::ground_height`] blends them.
    pub fn metres_at(&self, cell: WorldCell) -> Option<i32> {
        let (x, y) = self.height.grid.pixel_of(cell)?;
        Some(self.height.metres(x, y))
    }
}
