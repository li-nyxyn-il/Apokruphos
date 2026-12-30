//! Biomes, the party's latitude and region, its weather and daylight.

use super::*;

impl World {
    /// Sets each road's biomes along its line, for the encounter tables.
    pub fn set_road_biomes(&mut self, biomes: crate::encounter::RoadBiomes) {
        self.road_biomes = biomes;
    }

    /// Sets the biome map, for the encounter tables off the road.
    pub fn set_field_biomes(&mut self, biomes: crate::encounter::FieldBiomes) {
        self.field_biomes = Some(std::sync::Arc::new(biomes));
    }

    /// The biome under the party when it is off the road and the biome map
    /// is set.
    pub fn off_road_biome(&self) -> Option<&str> {
        let off = self.off_road.as_ref()?;
        self.field_biomes.as_ref()?.biome_at(off.cell)
    }

    /// The biome the party is walking through on the road from `from` to
    /// `to`, when it is on that road and the road has a biome profile.
    pub fn journey_biome(&self, from: PlaceId, to: PlaceId) -> Option<&str> {
        let journey = self.journey.as_ref()?;
        let same_road =
            (journey.from, journey.to) == (from, to) || (journey.from, journey.to) == (to, from);
        if !same_road {
            return None;
        }
        let key = |id: PlaceId| self.place(id).map(|p| p.key.clone());
        let (a, b) = (key(journey.from)?, key(journey.to)?);
        let (profile, reversed) = match self.road_biomes.get(&(a.clone(), b.clone())) {
            Some(profile) => (profile, false),
            None => (self.road_biomes.get(&(b, a))?, true),
        };
        let steps = profile.len();
        if steps == 0 {
            return None;
        }
        let length = u64::from(journey.length.walk_minutes()).max(1);
        let walked = u64::from(journey.walked.walk_minutes()).min(length);
        let mut index = ((walked * steps as u64) / length).min(steps as u64 - 1) as usize;
        if reversed {
            index = steps - 1 - index;
        }
        profile[index].as_deref()
    }

    /// Sets where the places sit on the strategic map, for the sun.
    pub fn set_map_layout(&mut self, layout: &crate::layout::MapLayout) {
        self.map_positions = layout.entries().clone();
    }

    /// The party's latitude from the map's positions: at its place, or on a
    /// road part way from one end to the other by the distance walked.
    /// `None` without the reference place or the party's place on the map.
    pub(super) fn party_map_latitude(&self) -> Option<i32> {
        let reference = self.map_positions.get(crate::sun::LATITUDE_REFERENCE)?.1;
        let y_of = |id: PlaceId| {
            self.place(id)
                .and_then(|place| self.map_positions.get(&place.key))
                .map(|&(_, y)| i64::from(y))
        };
        let y = match &self.journey {
            None if self.off_road.is_some() => i64::from(self.off_road.as_ref()?.cell.map_cell().y),
            Some(journey) => {
                let (from, to) = (y_of(journey.from)?, y_of(journey.to)?);
                let length = i64::from(journey.length.walk_minutes()).max(1);
                let walked = i64::from(journey.walked.walk_minutes()).min(length);
                from + (to - from) * walked / length
            }
            None => y_of(self.party_at)?,
        };
        Some(crate::sun::latitude_at_map_y(y, reference))
    }

    /// The region of the place the party is at, if it has one in the
    /// table: the region that owns the party's sun (spec §4.1).
    pub fn party_region(&self) -> Option<&Region> {
        self.place(self.party_at)
            .and_then(|place| place.region.as_ref())
            .and_then(|key| self.region(key))
    }

    /// The weather where the party is (Pixel Vista spec §6; visual only but
    /// for [`World::wraiths_abroad`], D4): its region's climate from `climates`, at the clock's hour.
    /// `None` when `climates` lacks that climate.
    pub fn party_weather(
        &self,
        climates: &crate::weather::Climates,
    ) -> Option<crate::weather::Weather> {
        let since = self.party_weather_since_epoch(climates, self.world_time())?;
        let mut weather = *since.last()?;
        if let Some(sky) = self.weather_override {
            weather.sky = sky;
            weather.visibility = sky.visibility();
        }
        Some(weather)
    }

    /// The weather where the party is for every hour from the start of this
    /// weather epoch to `time`, as drawn: a pinned sky
    /// ([`World::weather_override`]) is not in it. The view's clouds drift on
    /// its winds.
    pub fn party_weather_since_epoch(
        &self,
        climates: &crate::weather::Climates,
        time: crate::sun::WorldTime,
    ) -> Option<Vec<crate::weather::Weather>> {
        let region = self.party_region();
        let key = region.map_or(crate::weather::DEFAULT_CLIMATE, |r| r.climate());
        Some(crate::weather::weather_since_epoch(
            self.game_seed(),
            climates.climate(key)?,
            region.map_or("", |r| r.key.key()),
            crate::weather::absolute_hour(time),
        ))
    }

    /// True when the sun is up where the party is (spec D3): plain wraiths
    /// withdraw from a fight then (Fauna 6.8). Read at the start of each
    /// round, at the world clock's whole minute.
    pub fn is_daylight(&self) -> bool {
        crate::sun::is_daylight(self.world_time(), self.party_latitude())
    }

    /// True while the mountain wraiths may walk where the party is: at night,
    /// in fog (Fauna 6.8; Casimir, 21 Dec 2026).
    pub fn wraiths_abroad(&self) -> bool {
        !self.is_daylight()
            && self
                .party_weather(crate::weather::climates())
                .is_some_and(|w| w.sky == crate::weather::SkyState::Fog)
    }

    /// The name of the region a place is in, or `None` when the place has no
    /// region or is not in the table.
    pub fn region_name_of(&self, place: PlaceId) -> Option<&str> {
        let key = self.place(place)?.region.as_ref()?;
        self.region(key).map(|r| r.name.as_str())
    }
}
