//! World mode's document: the regions, places (with their sites) and roads
//! of the world folder as they are being edited, beside the world as it was
//! saved, with undo and redo. Every change is an [`EditOp`] through a
//! [`History`]. A row something else names by key cannot be deleted, or
//! have its key changed, until nothing names it. No egui here, so it can be
//! tested.
//!
//! The document also holds the strategic map's layout (`map_layout.ron`,
//! place key to map pixels), which the Map view edits and Save writes
//! beside the world folder.

use std::collections::BTreeMap;
use std::path::Path;

use varif_core::command::NEW_ROAD_ENCOUNTER_CHANCE;
use varif_core::layout::{layout_file_text, MapLayout};
use varif_core::{
    check_world_file, load_world_with, map_layout_warnings, person_file_text, save_world_dir,
    world_file_text, world_warnings, AuthoringDoc, Distance, EditOp, History, LakeData, ListOp,
    PersonFile, Place, PlaceKind, Region, RegionId, RiverData, RoadData, Site, SiteKind, TownGrid,
    World, WorldCell, WorldFile,
};

use super::town_paint::{blank_grid, free_cell, CELLS_PER_MAP_PIXEL};

use crate::render::strategic::MAP_SIZE;

use super::logic::key_problem;

/// The length a new road starts with.
pub const NEW_ROAD_LEAGUES: u32 = 10;

/// The world being edited, beside the world as it was saved.
#[derive(Clone, Debug)]
pub struct WorldDoc {
    /// The document being edited. Only its world is used here.
    pub doc: AuthoringDoc,
    pub history: History,
    /// What is on disk, so the editor can tell when there are unsaved changes.
    pub saved: WorldFile,
    /// The towns as they are on disk. They have the ground's heights as it
    /// was when they were saved, where the document's have it as it was when
    /// they were last laid out.
    towns_on_disk: Vec<TownGrid>,
    /// The layout as it is on disk.
    pub saved_layout: BTreeMap<String, (i32, i32)>,
}

/// The ground's height at a cell, in steps above sea level, and whether a
/// river or lake is on it.
pub type Ground = dyn Fn(WorldCell) -> (i16, bool);

/// The layout file of a world folder: `map_layout.ron` beside it, where the
/// game reads it.
pub fn layout_path(world_dir: &Path) -> std::path::PathBuf {
    world_dir.with_file_name("map_layout.ron")
}

/// What is wrong with the world as it stands, ready to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldProblems {
    /// What the loader refuses. Any of these stops a save.
    pub errors: Vec<String>,
    /// Worth a look, but the game runs.
    pub warnings: Vec<String>,
}

/// The edit that puts `after` at `at`, or at the end of the list; none when
/// it is there already.
fn put<T: Clone + PartialEq>(list: &[T], at: Option<usize>, after: T) -> Option<ListOp<T>> {
    match at {
        Some(index) if list[index] == after => None,
        Some(index) => Some(ListOp::Set {
            index,
            before: list[index].clone(),
            after,
        }),
        None => Some(ListOp::Insert {
            index: list.len(),
            item: after,
        }),
    }
}

fn unique(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|key| !taken(key))
        .expect("some number is free")
}

impl WorldDoc {
    /// A document with nothing unsaved and nothing to undo, and no layout.
    pub fn new(world: WorldFile) -> WorldDoc {
        WorldDoc {
            saved: world.clone(),
            towns_on_disk: world.towns.clone(),
            doc: AuthoringDoc {
                world,
                people: Default::default(),
                factions: None,
                layout: Default::default(),
            },
            history: History::new(),
            saved_layout: BTreeMap::new(),
        }
    }

    /// A document with the layout read from the text of `map_layout.ron`.
    pub fn with_layout(world: WorldFile, layout_text: &str) -> Result<WorldDoc, String> {
        let layout = MapLayout::from_text(layout_text)
            .map_err(|error| format!("map_layout.ron does not read: {error}"))?
            .entries()
            .clone();
        let mut doc = WorldDoc::new(world);
        doc.doc.layout = layout.clone();
        doc.saved_layout = layout;
        Ok(doc)
    }

    /// Where each place sits on the map, by place key, as it is being edited.
    pub fn layout(&self) -> &BTreeMap<String, (i32, i32)> {
        &self.doc.layout
    }

    /// Puts the place `key` at `after` on the map, in map pixels, or takes
    /// its spot away with `None`.
    pub fn set_layout(&mut self, key: &str, after: Option<(i32, i32)>) -> Result<(), String> {
        let before = self.doc.layout.get(key).copied();
        if before == after {
            return Ok(());
        }
        self.edit(EditOp::Layout {
            place: key.to_string(),
            before,
            after,
        })
    }

    /// The world as it is being edited.
    pub fn world(&self) -> &WorldFile {
        &self.doc.world
    }

    /// True when the world or the layout differs from what was last saved.
    pub fn is_dirty(&self) -> bool {
        self.doc.world != self.saved || self.doc.layout != self.saved_layout
    }

    fn edit(&mut self, op: EditOp) -> Result<(), String> {
        self.history
            .apply(&mut self.doc, op)
            .map_err(|error| format!("Not changed: {error}."))
    }

    /// Puts back the last step. `Ok(false)` when there is none.
    pub fn undo(&mut self) -> Result<bool, String> {
        self.history
            .undo(&mut self.doc)
            .map_err(|error| format!("Could not undo: {error}."))
    }

    /// Does again the last step undone. `Ok(false)` when there is none.
    pub fn redo(&mut self) -> Result<bool, String> {
        self.history
            .redo(&mut self.doc)
            .map_err(|error| format!("Could not redo: {error}."))
    }

    /// Starts a run of edits that undo as one, as typing into a field does
    /// from when it takes the focus.
    pub fn begin_typing(&mut self) {
        self.history.open_group();
    }

    /// Ends the run [`WorldDoc::begin_typing`] began, as the field loses
    /// the focus.
    pub fn end_typing(&mut self) {
        self.history.close_group();
    }

    /// Adds a place at the end of the list (a place's number in the game is
    /// its place in the list, so the others keep theirs), in the region of
    /// the place `near` if one is given, and returns its index.
    pub fn new_place(&mut self, near: Option<usize>) -> usize {
        let places = &self.world().places;
        let key = unique("place", |key| places.iter().any(|p| p.key == key));
        let region = near
            .and_then(|at| places.get(at))
            .and_then(|place| place.region.clone());
        let index = places.len();
        let place = Place {
            key,
            name: "New place".to_string(),
            kind: PlaceKind::Town,
            region,
            county: None,
            temple: None,
            sites: Vec::new(),
            unconnected: false,
            elevation: None,
            notes: String::new(),
            grid: None,
        };
        self.edit(EditOp::Places(ListOp::Insert { index, item: place }))
            .expect("a row can always go at the end");
        index
    }

    /// Replaces the place at `index`. Its key may only change while nothing
    /// names it.
    pub fn set_place(
        &mut self,
        index: usize,
        after: Place,
        people: &[PersonFile],
    ) -> Result<(), String> {
        let before = self.place(index)?.clone();
        if before == after {
            return Ok(());
        }
        if before.key != after.key {
            refuse_if_named(
                "keeps its key",
                &before.key,
                self.place_users(&before.key, people),
            )?;
        }
        let spot = self.doc.layout.get(&before.key).copied();
        let moves = spot.is_some() && before.key != after.key;
        let (old_key, new_key) = (before.key.clone(), after.key.clone());
        let set = EditOp::Places(ListOp::Set {
            index,
            before,
            after,
        });
        if !moves {
            return self.edit(set);
        }
        // The place's spot on the map goes with its key, in the same step.
        self.edit(EditOp::Group(vec![
            set,
            EditOp::Layout {
                place: old_key,
                before: spot,
                after: None,
            },
            EditOp::Layout {
                place: new_key.clone(),
                before: self.doc.layout.get(&new_key).copied(),
                after: spot,
            },
        ]))
    }

    /// Takes away the place at `index`, if nothing names it.
    pub fn delete_place(&mut self, index: usize, people: &[PersonFile]) -> Result<(), String> {
        let item = self.place(index)?.clone();
        refuse_if_named(
            "cannot be deleted",
            &item.key,
            self.place_users(&item.key, people),
        )?;
        let spot = self.doc.layout.get(&item.key).copied();
        let key = item.key.clone();
        let remove = EditOp::Places(ListOp::Remove { index, item });
        match spot {
            None => self.edit(remove),
            // Its spot on the map goes with it, in the same step.
            Some(spot) => self.edit(EditOp::Group(vec![
                remove,
                EditOp::Layout {
                    place: key,
                    before: Some(spot),
                    after: None,
                },
            ])),
        }
    }

    /// What names the place `key`, a sentence each: roads, gates that face
    /// it, the start, its town grid, and the people who stand or walk there.
    /// `people` are the people files beside the world's own cast.
    pub fn place_users(&self, key: &str, people: &[PersonFile]) -> Vec<String> {
        let world = self.world();
        let mut found = Vec::new();
        for road in &world.roads {
            if road.from == key || road.to == key {
                found.push(format!("the road from {} to {}", road.from, road.to));
            }
        }
        for place in world.places.iter().filter(|p| p.key != key) {
            for site in place
                .sites
                .iter()
                .filter(|s| s.faces.iter().any(|f| f == key))
            {
                found.push(format!("the {} of {} faces it", site.key, place.key));
            }
        }
        if world.start.party_at == key {
            found.push("the game starts there".to_string());
        }
        if world.towns.iter().any(|town| town.place == key) {
            found.push("its town grid in towns.ron".to_string());
        }
        for person in world.people.iter().chain(people) {
            let mut said = Vec::new();
            if person.at == key {
                said.push(format!("{} is there", person.key));
            }
            let walks = person.schedule.spans.iter().any(|span| {
                span.place == key
                    || span.road_from.as_deref() == Some(key)
                    || span.road_to.as_deref() == Some(key)
            });
            if walks {
                said.push(format!("{}'s schedule goes there", person.key));
            }
            for sentence in said {
                if !found.contains(&sentence) {
                    found.push(sentence);
                }
            }
        }
        found
    }

    /// Adds a site at the end of the place's sites and returns its index.
    /// A place's first site is its gate, where a party comes in.
    pub fn new_site(&mut self, place: usize) -> Result<usize, String> {
        let sites = &self.place(place)?.sites;
        let index = sites.len();
        let site = if sites.is_empty() {
            Site {
                key: "gate".to_string(),
                name: "Gate".to_string(),
                kind: SiteKind::Gate,
                faces: Vec::new(),
            }
        } else {
            Site {
                key: unique("site", |key| sites.iter().any(|s| s.key == key)),
                name: "New site".to_string(),
                kind: SiteKind::Landmark,
                faces: Vec::new(),
            }
        };
        let insert = EditOp::Sites {
            place,
            op: ListOp::Insert {
                index,
                item: site.clone(),
            },
        };
        // With a town grid, the site stands on a free cell from the start,
        // in the same step, so it is not an error the moment it is made.
        let key = self.place(place)?.key.clone();
        let placed = self.town_of(&key).and_then(|town| {
            let before = self.world().towns[town].clone();
            let mut with_site = self.place(place).ok()?.clone();
            with_site.sites.push(site.clone());
            let cell = free_cell(&before, &with_site)?;
            let mut after = before.clone();
            after.sites.insert(site.key.clone(), cell);
            Some(EditOp::Towns(ListOp::Set {
                index: town,
                before,
                after,
            }))
        });
        match placed {
            Some(set) => self.edit(EditOp::Group(vec![insert, set]))?,
            None => self.edit(insert)?,
        }
        Ok(index)
    }

    /// The index of the town grid of the place `key`, if it has one.
    pub fn town_of(&self, key: &str) -> Option<usize> {
        self.world().towns.iter().position(|town| town.place == key)
    }

    /// Makes a blank town grid for the place at `place` (see
    /// [`blank_grid`]), with its origin from the place's spot on the map,
    /// and returns its index.
    pub fn new_town(&mut self, place: usize) -> Result<usize, String> {
        let place = self.place(place)?.clone();
        if place.sites.is_empty() {
            return Err(format!(
                "{} has no sites to walk to; add its gate first.",
                place.key
            ));
        }
        if self.town_of(&place.key).is_some() {
            return Err(format!("{} already has a town grid.", place.key));
        }
        let origin = self
            .layout()
            .get(&place.key)
            .map(|&(x, y)| (x * CELLS_PER_MAP_PIXEL, y * CELLS_PER_MAP_PIXEL))
            .unwrap_or((0, 0));
        let index = self.world().towns.len();
        self.edit(EditOp::Towns(ListOp::Insert {
            index,
            item: blank_grid(&place, origin),
        }))?;
        Ok(index)
    }

    /// Replaces the town grid at `index`, as a stroke of the painter does.
    pub fn set_town(&mut self, index: usize, after: TownGrid) -> Result<(), String> {
        let before = self
            .world()
            .towns
            .get(index)
            .ok_or_else(|| format!("There is no town grid {index}."))?
            .clone();
        if before == after {
            return Ok(());
        }
        self.edit(EditOp::Towns(ListOp::Set {
            index,
            before,
            after,
        }))
    }

    /// Takes away the town grid at `index`. Its place can no longer be
    /// walked about in.
    pub fn delete_town(&mut self, index: usize) -> Result<(), String> {
        let item = self
            .world()
            .towns
            .get(index)
            .ok_or_else(|| format!("There is no town grid {index}."))?
            .clone();
        self.edit(EditOp::Towns(ListOp::Remove { index, item }))
    }

    /// Replaces a site. Its key may only change while nothing names it.
    pub fn set_site(
        &mut self,
        place: usize,
        index: usize,
        after: Site,
        people: &[PersonFile],
    ) -> Result<(), String> {
        let before = self.site(place, index)?.clone();
        if before == after {
            return Ok(());
        }
        if before.key != after.key {
            let users = self.site_users(place, &before.key, people);
            refuse_if_named("keeps its key", &before.key, users)?;
        }
        self.edit(EditOp::Sites {
            place,
            op: ListOp::Set {
                index,
                before,
                after,
            },
        })
    }

    /// Takes away a site, if nothing names it.
    pub fn delete_site(
        &mut self,
        place: usize,
        index: usize,
        people: &[PersonFile],
    ) -> Result<(), String> {
        let item = self.site(place, index)?.clone();
        let users = self.site_users(place, &item.key, people);
        refuse_if_named("cannot be deleted", &item.key, users)?;
        self.edit(EditOp::Sites {
            place,
            op: ListOp::Remove { index, item },
        })
    }

    /// Adds a site at the end of the place's list.
    pub fn add_site(&mut self, place: usize, item: Site) -> Result<(), String> {
        let index = self.place(place)?.sites.len();
        self.edit(EditOp::Sites {
            place,
            op: ListOp::Insert { index, item },
        })
    }

    /// Takes a site out of a place's town and off its list, in one step, if
    /// nothing else names it.
    pub fn delete_town_site(
        &mut self,
        place: &str,
        site: &str,
        people: &[PersonFile],
    ) -> Result<(), String> {
        let at = self.world().places.iter().position(|p| p.key == place);
        let at = at.ok_or_else(|| format!("There is no place {place}."))?;
        let index = (self.world().places[at].sites.iter()).position(|s| s.key == site);
        let index = index.ok_or_else(|| format!("{place} has no site {site}."))?;
        let Some(town) = self.town_of(place) else {
            return self.delete_site(at, index, people);
        };
        let mut users = self.site_users(at, site, people);
        let its_own = format!("the town grid of {place} has it on a cell");
        users.retain(|user| *user != its_own);
        refuse_if_named("cannot be taken away", site, users)?;
        let before = self.world().towns[town].clone();
        let mut after = before.clone();
        after.sites.remove(site);
        let item = self.site(at, index)?.clone();
        self.edit(EditOp::Group(vec![
            EditOp::Towns(ListOp::Set {
                index: town,
                before,
                after,
            }),
            EditOp::Sites {
                place: at,
                op: ListOp::Remove { index, item },
            },
        ]))
    }

    /// What names the site `key` of the place at `place`: its town grid, and
    /// the people who stand there, walk there or test for the party there.
    pub fn site_users(&self, place: usize, key: &str, people: &[PersonFile]) -> Vec<String> {
        let world = self.world();
        let Some(place) = world.places.get(place) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let gridded = world
            .towns
            .iter()
            .any(|town| town.place == place.key && town.sites.contains_key(key));
        if gridded {
            found.push(format!("the town grid of {} has it on a cell", place.key));
        }
        let test = format!("PartyAtSite(\"{key}\")");
        for person in world.people.iter().chain(people) {
            let mut said = Vec::new();
            if person.at == place.key && person.site.as_deref() == Some(key) {
                said.push(format!("{} is there", person.key));
            }
            let walks = person
                .schedule
                .spans
                .iter()
                .any(|span| span.place == place.key && span.site.as_deref() == Some(key));
            if walks {
                said.push(format!("{}'s schedule goes there", person.key));
            }
            if person.at == place.key
                && person.tree.is_some()
                && person_file_text(person).contains(&test)
            {
                said.push(format!(
                    "{}'s dialogue tests for the party there",
                    person.key
                ));
            }
            for sentence in said {
                if !found.contains(&sentence) {
                    found.push(sentence);
                }
            }
        }
        found
    }

    /// Adds a road from the place at `from` (the first place if none) to
    /// the first other place it has no road to yet, and returns its index.
    pub fn new_road(&mut self, from: Option<usize>) -> Result<usize, String> {
        let world = self.world();
        if world.places.len() < 2 {
            return Err("A road needs two places.".to_string());
        }
        let from = &world.places[from.filter(|&at| at < world.places.len()).unwrap_or(0)].key;
        let joined = |to: &str| {
            world.roads.iter().any(|road| {
                (road.from == *from && road.to == to) || (road.to == *from && road.from == to)
            })
        };
        let others = || {
            world
                .places
                .iter()
                .map(|p| &p.key)
                .filter(|key| *key != from)
        };
        let to = others()
            .find(|key| !joined(key))
            .or_else(|| others().next())
            .expect("there is another place")
            .clone();
        let from_at = world.places.iter().position(|p| p.key == *from);
        let to_at = world.places.iter().position(|p| p.key == to);
        let (Some(from), Some(to)) = (from_at, to_at) else {
            return Err("A road needs two places.".to_string());
        };
        self.new_road_between(from, to, Distance::from_leagues(NEW_ROAD_LEAGUES))
    }

    /// Adds a road `leagues` long from the place at `from` to the place at
    /// `to`, as the road-draw tool does, and returns its index.
    pub fn new_road_between(
        &mut self,
        from: usize,
        to: usize,
        leagues: Distance,
    ) -> Result<usize, String> {
        if from == to {
            return Err("A road joins two different places.".to_string());
        }
        let road = RoadData {
            from: self.place(from)?.key.clone(),
            to: self.place(to)?.key.clone(),
            leagues,
            encounter_chance: NEW_ROAD_ENCOUNTER_CHANCE,
            crossings: Vec::new(),
            notes: String::new(),
            shape: Vec::new(),
            nodes: Vec::new(),
            line: Vec::new(),
            leaguestones: Vec::new(),
        };
        let index = self.world().roads.len();
        self.edit(EditOp::Roads(ListOp::Insert { index, item: road }))?;
        Ok(index)
    }

    /// Replaces the road at `index`. Nothing names a road, so anything may
    /// change.
    pub fn set_road(&mut self, index: usize, after: RoadData) -> Result<(), String> {
        let before = self.road(index)?.clone();
        if before == after {
            return Ok(());
        }
        self.edit(EditOp::Roads(ListOp::Set {
            index,
            before,
            after,
        }))
    }

    /// Takes away the road at `index`.
    pub fn delete_road(&mut self, index: usize) -> Result<(), String> {
        let item = self.road(index)?.clone();
        self.edit(EditOp::Roads(ListOp::Remove { index, item }))
    }

    /// A key no river or lake has yet.
    pub fn new_water_key(&self, base: &str) -> String {
        let water = &self.world().water;
        unique(base, |key| {
            water.rivers.iter().any(|r| r.key == key) || water.lakes.iter().any(|l| l.key == key)
        })
    }

    /// Puts `after` in the place of the river with its key, or adds it.
    pub fn put_river(&mut self, after: RiverData) -> Result<(), String> {
        let rivers = &self.world().water.rivers;
        let at = rivers.iter().position(|r| r.key == after.key);
        match put(rivers, at, after) {
            Some(op) => self.edit(EditOp::Rivers(op)),
            None => Ok(()),
        }
    }

    /// Puts `after` in the place of the lake with its key, or adds it.
    pub fn put_lake(&mut self, after: LakeData) -> Result<(), String> {
        let lakes = &self.world().water.lakes;
        let at = lakes.iter().position(|l| l.key == after.key);
        match put(lakes, at, after) {
            Some(op) => self.edit(EditOp::Lakes(op)),
            None => Ok(()),
        }
    }

    /// Takes away the river or lake with this key.
    pub fn delete_water(&mut self, key: &str) -> Result<(), String> {
        let water = &self.world().water;
        if let Some(index) = water.rivers.iter().position(|r| r.key == key) {
            let item = water.rivers[index].clone();
            return self.edit(EditOp::Rivers(ListOp::Remove { index, item }));
        }
        if let Some(index) = water.lakes.iter().position(|l| l.key == key) {
            let item = water.lakes[index].clone();
            return self.edit(EditOp::Lakes(ListOp::Remove { index, item }));
        }
        Ok(())
    }

    /// Adds a region at the end of the list and returns its index.
    pub fn new_region(&mut self) -> usize {
        let regions = &self.world().regions;
        let key = unique("region", |key| regions.iter().any(|r| r.key.key() == key));
        let index = regions.len();
        let region = Region {
            key: RegionId::new(key),
            name: "New region".to_string(),
            notes: String::new(),
            latitude_mdeg: None,
            sun_colour: None,
            climate: None,
        };
        self.edit(EditOp::Regions(ListOp::Insert {
            index,
            item: region,
        }))
        .expect("a row can always go at the end");
        index
    }

    /// Replaces the region at `index`. Its key may only change while no
    /// place is in it.
    pub fn set_region(&mut self, index: usize, after: Region) -> Result<(), String> {
        let before = self.region(index)?.clone();
        if before == after {
            return Ok(());
        }
        if before.key != after.key {
            let key = before.key.key().to_string();
            refuse_if_named("keeps its key", &key, self.region_users(&key))?;
        }
        self.edit(EditOp::Regions(ListOp::Set {
            index,
            before,
            after,
        }))
    }

    /// Takes away the region at `index`, if no place is in it.
    pub fn delete_region(&mut self, index: usize) -> Result<(), String> {
        let item = self.region(index)?.clone();
        let key = item.key.key().to_string();
        refuse_if_named("cannot be deleted", &key, self.region_users(&key))?;
        self.edit(EditOp::Regions(ListOp::Remove { index, item }))
    }

    /// The places in the region `key`, a sentence each.
    pub fn region_users(&self, key: &str) -> Vec<String> {
        self.world()
            .places
            .iter()
            .filter(|place| place.region.as_ref().is_some_and(|r| r.key() == key))
            .map(|place| format!("{} is in it", place.key))
            .collect()
    }

    /// What is wrong with the world as it stands, checked as the game loads
    /// it: keys first, then the loader's first error, or, when it loads,
    /// its warnings. `factions` is the text of the factions file and
    /// `people` the people files, as (key, text).
    pub fn problems(&self, factions: Option<&str>, people: &[(String, String)]) -> WorldProblems {
        self.check(factions, people).0
    }

    /// [`WorldDoc::problems`], and the world as the game would load it when
    /// it loads at all, from one load.
    pub fn check(
        &self,
        factions: Option<&str>,
        people: &[(String, String)],
    ) -> (WorldProblems, Option<World>) {
        let world = self.world();
        let mut problems = WorldProblems::default();
        for place in &world.places {
            if let Some(problem) = key_problem(&place.key) {
                problems
                    .errors
                    .push(format!("Place {}: {problem}", place.name));
            }
            for site in &place.sites {
                if let Some(problem) = key_problem(&site.key) {
                    problems
                        .errors
                        .push(format!("Site {} of {}: {problem}", site.name, place.key));
                }
            }
        }
        for region in &world.regions {
            if let Some(problem) = key_problem(region.key.key()) {
                problems
                    .errors
                    .push(format!("Region {}: {problem}", region.name));
            }
        }
        if let Err(error) = check_world_file(world, factions, people) {
            problems.errors.push(error.to_string());
        }
        let mut world_loaded = None;
        if problems.errors.is_empty() {
            match load_world_with(&world_file_text(world), factions, people) {
                Ok(loaded) => {
                    problems
                        .warnings
                        .extend(world_warnings(&loaded).iter().map(ToString::to_string));
                    // With no layout at all the map lays every place out
                    // itself, so there is nothing to warn of.
                    if !self.doc.layout.is_empty() {
                        let text = layout_file_text("", &self.doc.layout);
                        match map_layout_warnings(&loaded, &text, MAP_SIZE.x, MAP_SIZE.y) {
                            Ok(found) => problems
                                .warnings
                                .extend(found.iter().map(ToString::to_string)),
                            Err(error) => problems.errors.push(error.to_string()),
                        }
                    }
                    world_loaded = Some(loaded);
                }
                Err(error) => problems.errors.push(error.to_string()),
            }
        } else {
            // A key the editor refuses may still load, and the views want
            // the loaded world whenever there is one.
            world_loaded = load_world_with(&world_file_text(world), factions, people).ok();
        }
        (problems, world_loaded)
    }

    /// Writes the regions, places and roads that changed into the world
    /// folder `dir`, after checking the world as the game would load it.
    /// Nothing is written while there is an error. Gives the files written.
    ///
    /// The towns take their copies of the ground from `ground` on the way,
    /// where it is known ([`TownGrid::with_ground`]). That is not a change to
    /// the document, so there is nothing of it to undo.
    pub fn save(
        &mut self,
        dir: &Path,
        ground: Option<&Ground>,
        factions: Option<&str>,
        people: &[(String, String)],
    ) -> Result<Vec<&'static str>, String> {
        let world = self.world().clone();
        let mut written = self.write(dir, &world, ground, factions, people)?;
        self.saved = world;
        if self.doc.layout != self.saved_layout {
            let path = layout_path(dir);
            // Written over what is on disk now, in case it was edited by hand.
            let old = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
            };
            let mut text = layout_file_text(&old, &self.doc.layout);
            if old.contains("\r\n") {
                text = text.replace('\n', "\r\n");
            }
            std::fs::write(&path, &text)
                .map_err(|error| format!("Could not save {}: {error}", path.display()))?;
            self.saved_layout = self.doc.layout.clone();
            written.push("map_layout.ron");
        }
        Ok(written)
    }

    /// Writes the towns again as they were last saved, with their copies of
    /// the ground taken from `ground`, after the ground itself was changed.
    pub fn save_ground(
        &mut self,
        dir: &Path,
        ground: &Ground,
        factions: Option<&str>,
        people: &[(String, String)],
    ) -> Result<Vec<&'static str>, String> {
        let world = self.saved.clone();
        self.write(dir, &world, Some(ground), factions, people)
    }

    /// Writes what differs between `world` and the files on disk.
    fn write(
        &mut self,
        dir: &Path,
        world: &WorldFile,
        ground: Option<&Ground>,
        factions: Option<&str>,
        people: &[(String, String)],
    ) -> Result<Vec<&'static str>, String> {
        let mut on_disk = self.saved.clone();
        on_disk.towns = self.towns_on_disk.clone();
        let mut after = world.clone();
        if let Some(ground) = ground {
            after.towns = (world.towns.iter())
                .map(|town| town.with_ground(ground))
                .collect();
        }
        if after == on_disk {
            return Ok(Vec::new());
        }
        let as_written = WorldDoc {
            doc: AuthoringDoc {
                world: after,
                ..self.doc.clone()
            },
            ..self.clone()
        };
        if let Some(error) = as_written.problems(factions, people).errors.first() {
            return Err(format!("Not saved: {error}"));
        }
        let after = as_written.doc.world;
        let written = save_world_dir(dir, &on_disk, &after)
            .map_err(|error| format!("Could not save: {error}"))?;
        self.towns_on_disk = after.towns;
        Ok(written)
    }

    fn place(&self, index: usize) -> Result<&Place, String> {
        self.world()
            .places
            .get(index)
            .ok_or_else(|| format!("There is no place {index}."))
    }

    fn site(&self, place: usize, index: usize) -> Result<&Site, String> {
        self.place(place)?
            .sites
            .get(index)
            .ok_or_else(|| format!("There is no site {index} at place {place}."))
    }

    fn road(&self, index: usize) -> Result<&RoadData, String> {
        self.world()
            .roads
            .get(index)
            .ok_or_else(|| format!("There is no road {index}."))
    }

    fn region(&self, index: usize) -> Result<&Region, String> {
        self.world()
            .regions
            .get(index)
            .ok_or_else(|| format!("There is no region {index}."))
    }
}

/// `Ok` when nothing names `key`; otherwise why not, naming what does.
fn refuse_if_named(what: &str, key: &str, users: Vec<String>) -> Result<(), String> {
    if users.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{key} {what} while something names it: {}.",
            users.join("; ")
        ))
    }
}

#[cfg(test)]
mod tests;
