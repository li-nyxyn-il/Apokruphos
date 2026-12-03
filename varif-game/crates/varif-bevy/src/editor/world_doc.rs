//! World mode's document: the regions, places (with their sites) and roads
//! of the world folder as they are being edited, beside the world as it was
//! saved, with undo and redo. Every change is an [`EditOp`] through a
//! [`History`]. A row something else names by key cannot be deleted, or
//! have its key changed, until nothing names it. No egui here, so it can be
//! tested.

use std::path::Path;

use varif_core::command::NEW_ROAD_ENCOUNTER_CHANCE;
use varif_core::{
    check_world_file, load_world_with, person_file_text, save_world_dir, world_file_text,
    world_warnings, AuthoringDoc, Distance, EditOp, History, ListOp, PersonFile, Place, PlaceKind,
    Region, RegionId, RoadData, Site, SiteKind, WorldFile,
};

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
}

/// What is wrong with the world as it stands, ready to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldProblems {
    /// What the loader refuses. Any of these stops a save.
    pub errors: Vec<String>,
    /// Worth a look, but the game runs.
    pub warnings: Vec<String>,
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
    /// A document with nothing unsaved and nothing to undo.
    pub fn new(world: WorldFile) -> WorldDoc {
        WorldDoc {
            saved: world.clone(),
            doc: AuthoringDoc {
                world,
                people: Default::default(),
                factions: None,
                layout: Default::default(),
            },
            history: History::new(),
        }
    }

    /// The world as it is being edited.
    pub fn world(&self) -> &WorldFile {
        &self.doc.world
    }

    /// True when the world differs from what was last saved.
    pub fn is_dirty(&self) -> bool {
        self.doc.world != self.saved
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
            temple: None,
            sites: Vec::new(),
            unconnected: false,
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
        self.edit(EditOp::Places(ListOp::Set {
            index,
            before,
            after,
        }))
    }

    /// Takes away the place at `index`, if nothing names it.
    pub fn delete_place(&mut self, index: usize, people: &[PersonFile]) -> Result<(), String> {
        let item = self.place(index)?.clone();
        refuse_if_named(
            "cannot be deleted",
            &item.key,
            self.place_users(&item.key, people),
        )?;
        self.edit(EditOp::Places(ListOp::Remove { index, item }))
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
        self.edit(EditOp::Sites {
            place,
            op: ListOp::Insert { index, item: site },
        })?;
        Ok(index)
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
        let road = RoadData {
            from: from.clone(),
            to,
            leagues: Distance::from_leagues(NEW_ROAD_LEAGUES),
            encounter_chance: NEW_ROAD_ENCOUNTER_CHANCE,
            crossings: Vec::new(),
            notes: String::new(),
        };
        let index = world.roads.len();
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

    /// Adds a region at the end of the list and returns its index.
    pub fn new_region(&mut self) -> usize {
        let regions = &self.world().regions;
        let key = unique("region", |key| regions.iter().any(|r| r.key.key() == key));
        let index = regions.len();
        let region = Region {
            key: RegionId::new(key),
            name: "New region".to_string(),
            notes: String::new(),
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
        if problems.errors.is_empty() {
            match load_world_with(&world_file_text(world), factions, people) {
                Ok(loaded) => problems
                    .warnings
                    .extend(world_warnings(&loaded).iter().map(ToString::to_string)),
                Err(error) => problems.errors.push(error.to_string()),
            }
        }
        problems
    }

    /// Writes the regions, places and roads that changed into the world
    /// folder `dir`, after checking the world as the game would load it.
    /// Nothing is written while there is an error. Gives the files written.
    pub fn save(
        &mut self,
        dir: &Path,
        factions: Option<&str>,
        people: &[(String, String)],
    ) -> Result<Vec<&'static str>, String> {
        let problems = self.problems(factions, people);
        if let Some(error) = problems.errors.first() {
            return Err(format!("Not saved: {error}"));
        }
        let world = self.world().clone();
        let written = save_world_dir(dir, &self.saved, &world)
            .map_err(|error| format!("Could not save: {error}"))?;
        self.saved = world;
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
mod tests {
    use super::*;
    use crate::editor::logic::{data_copy, TEST_MAIN};
    use std::path::PathBuf;
    use varif_core::{parse_world_file, read_people_dir, read_world_dir, SpanData};

    fn doc() -> WorldDoc {
        WorldDoc::new(parse_world_file(TEST_MAIN).unwrap())
    }

    fn place_index(doc: &WorldDoc, key: &str) -> usize {
        doc.world()
            .places
            .iter()
            .position(|p| p.key == key)
            .unwrap()
    }

    fn data() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    fn person_at(key: &str, place: &str, site: Option<&str>) -> PersonFile {
        PersonFile {
            key: key.to_string(),
            name: key.to_string(),
            at: place.to_string(),
            site: site.map(str::to_string),
            ..PersonFile::default()
        }
    }

    #[test]
    fn a_new_place_is_added_at_the_end_with_a_free_key_and_undo_takes_it_away() {
        let mut doc = doc();
        let count = doc.world().places.len();
        let near = place_index(&doc, "atzhaim");
        let first = doc.new_place(Some(near));
        let second = doc.new_place(None);
        assert_eq!((first, second), (count, count + 1));
        let places = &doc.world().places;
        assert_eq!(places[first].key, "place");
        assert_eq!(places[second].key, "place-2");
        assert_eq!(places[first].region, places[near].region);
        assert!(places[first].sites.is_empty());
        assert!(doc.is_dirty());
        assert_eq!(doc.undo(), Ok(true));
        assert_eq!(doc.undo(), Ok(true));
        assert_eq!(doc.world().places.len(), count);
        assert!(!doc.is_dirty());
        assert_eq!(doc.redo(), Ok(true));
        assert_eq!(doc.world().places.len(), count + 1);
    }

    #[test]
    fn a_place_a_road_names_keeps_its_key_and_cannot_be_deleted() {
        let mut doc = doc();
        let at = place_index(&doc, "yhlgrym");
        let users = doc.place_users("yhlgrym", &[]);
        assert!(
            users
                .iter()
                .any(|u| u.contains("road") && u.contains("falls")),
            "{users:?}"
        );
        let mut renamed = doc.world().places[at].clone();
        renamed.key = "yhlgrym-2".to_string();
        assert!(doc.set_place(at, renamed, &[]).is_err());
        assert!(doc.delete_place(at, &[]).is_err());
        assert_eq!(doc.world().places[at].key, "yhlgrym");
        assert!(!doc.is_dirty());

        // Anything but the key may change.
        let mut changed = doc.world().places[at].clone();
        changed.name = "Yhlgrym the Old".to_string();
        changed.notes = "Renamed in the editor.".to_string();
        assert_eq!(doc.set_place(at, changed.clone(), &[]), Ok(()));
        assert_eq!(doc.world().places[at], changed);
    }

    #[test]
    fn a_place_a_person_stands_in_is_named_by_them() {
        let doc = doc();
        let mut walker = person_at("walker", "falls", None);
        walker.schedule.spans.push(SpanData {
            hours: 4,
            place: "heedhaim".to_string(),
            ..SpanData::default()
        });
        let people = [person_at("stander", "hylhaim", None), walker];
        assert!(doc
            .place_users("hylhaim", &people)
            .iter()
            .any(|u| u.contains("stander")));
        assert!(doc
            .place_users("heedhaim", &people)
            .iter()
            .any(|u| u.contains("walker")));
    }

    #[test]
    fn a_place_nothing_names_can_be_rekeyed_and_deleted() {
        let mut doc = doc();
        let at = doc.new_place(None);
        assert!(doc.place_users("place", &[]).is_empty());
        let mut renamed = doc.world().places[at].clone();
        renamed.key = "new-keep".to_string();
        assert_eq!(doc.set_place(at, renamed, &[]), Ok(()));
        assert_eq!(doc.world().places[at].key, "new-keep");
        assert_eq!(doc.delete_place(at, &[]), Ok(()));
        assert!(doc.world().places.iter().all(|p| p.key != "new-keep"));
    }

    #[test]
    fn the_first_site_of_a_place_is_a_gate() {
        let mut doc = doc();
        let at = doc.new_place(None);
        let gate = doc.new_site(at).unwrap();
        let next = doc.new_site(at).unwrap();
        let sites = &doc.world().places[at].sites;
        assert_eq!((gate, next), (0, 1));
        assert_eq!(sites[0].kind, SiteKind::Gate);
        assert_ne!(sites[1].kind, SiteKind::Gate);
        assert_ne!(sites[0].key, sites[1].key);
    }

    #[test]
    fn a_site_a_town_grid_or_a_person_names_is_kept() {
        let mut doc = doc();
        let at = place_index(&doc, "yhlgrym");
        let grid_site = doc.world().towns[0].sites.keys().next().unwrap().clone();
        let town_place = place_index(&doc, &doc.world().towns[0].place.clone());
        let index = doc.world().places[town_place]
            .sites
            .iter()
            .position(|s| s.key == grid_site)
            .unwrap();
        assert!(doc.delete_site(town_place, index, &[]).is_err());

        let inn = doc.world().places[at]
            .sites
            .iter()
            .position(|s| s.key == "inn")
            .unwrap();
        let people = [person_at("keeper", "yhlgrym", Some("inn"))];
        assert!(!doc.site_users(at, "inn", &people).is_empty());
        assert!(doc.delete_site(at, inn, &people).is_err());
        let mut renamed = doc.world().places[at].sites[inn].clone();
        renamed.key = "tavern".to_string();
        assert!(doc.set_site(at, inn, renamed, &people).is_err());
    }

    #[test]
    fn a_new_road_starts_at_the_place_given_and_typing_is_one_undo_step() {
        let mut doc = doc();
        let from = place_index(&doc, "atzhaim");
        let index = doc.new_road(Some(from)).unwrap();
        let road = doc.world().roads[index].clone();
        assert_eq!(road.from, "atzhaim");
        assert_ne!(road.to, road.from);
        assert_eq!(road.leagues, Distance::from_leagues(NEW_ROAD_LEAGUES));
        assert_eq!(road.encounter_chance, NEW_ROAD_ENCOUNTER_CHANCE);

        doc.begin_typing();
        for note in ["A", "A n", "A new road"] {
            let mut typed = doc.world().roads[index].clone();
            typed.notes = note.to_string();
            doc.set_road(index, typed).unwrap();
        }
        doc.end_typing();
        assert_eq!(doc.world().roads[index].notes, "A new road");
        assert_eq!(doc.undo(), Ok(true));
        assert_eq!(doc.world().roads[index], road);
        assert_eq!(doc.undo(), Ok(true));
        assert_eq!(doc.world().roads.len(), index);
        assert_eq!(doc.delete_road(0).map(|_| ()), Ok(()));
    }

    #[test]
    fn a_region_a_place_names_keeps_its_key_and_cannot_be_deleted() {
        let mut doc = doc();
        let at = doc
            .world()
            .regions
            .iter()
            .position(|r| r.key == RegionId::new("shentzlia"))
            .unwrap();
        assert!(doc
            .region_users("shentzlia")
            .iter()
            .any(|u| u.contains("yhlgrym")));
        assert!(doc.delete_region(at).is_err());
        let mut renamed = doc.world().regions[at].clone();
        renamed.key = RegionId::new("valley");
        assert!(doc.set_region(at, renamed).is_err());

        let new = doc.new_region();
        assert_eq!(doc.world().regions[new].key, RegionId::new("region"));
        assert_eq!(doc.delete_region(new), Ok(()));
    }

    #[test]
    fn the_problems_are_the_checks_errors_then_its_warnings() {
        let mut doc = doc();
        let people = read_people_dir(&data().join("people")).unwrap();
        let factions = std::fs::read_to_string(data().join("factions.ron")).unwrap();
        let problems = doc.problems(Some(&factions), &people);
        assert!(problems.errors.is_empty(), "{problems:?}");
        assert!(
            problems.warnings.iter().any(|w| w.contains("ulugrozt")),
            "{problems:?}"
        );

        let index = doc.new_road(Some(0)).unwrap();
        let mut road = doc.world().roads[index].clone();
        road.to = "nowhere".to_string();
        doc.set_road(index, road).unwrap();
        let problems = doc.problems(Some(&factions), &people);
        assert!(
            problems.errors.iter().any(|e| e.contains("nowhere")),
            "{problems:?}"
        );

        let at = doc.new_place(None);
        let mut bad = doc.world().places[at].clone();
        bad.key = "Bad Key".to_string();
        doc.set_place(at, bad, &[]).unwrap();
        let problems = doc.problems(Some(&factions), &people);
        assert!(
            problems.errors.iter().any(|e| e.contains("Bad Key")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_save_writes_the_world_folder_and_leaves_nothing_unsaved() {
        let dir = data_copy();
        let world_dir = dir.join("world");
        let people = read_people_dir(&dir.join("people")).unwrap();
        let factions = std::fs::read_to_string(dir.join("factions.ron")).unwrap();
        let mut doc =
            WorldDoc::new(parse_world_file(&read_world_dir(&world_dir).unwrap()).unwrap());
        let at = doc.new_place(None);
        doc.new_road(Some(at)).unwrap();
        let written = doc.save(&world_dir, Some(&factions), &people).unwrap();
        assert_eq!(written, vec!["places.ron", "roads.ron"]);
        assert!(!doc.is_dirty());
        let again = parse_world_file(&read_world_dir(&world_dir).unwrap()).unwrap();
        assert_eq!(&again, doc.world());
    }

    #[test]
    fn a_save_is_refused_while_there_is_an_error() {
        let dir = data_copy();
        let world_dir = dir.join("world");
        let before = std::fs::read_to_string(world_dir.join("roads.ron")).unwrap();
        let mut doc =
            WorldDoc::new(parse_world_file(&read_world_dir(&world_dir).unwrap()).unwrap());
        let index = doc.new_road(Some(0)).unwrap();
        let mut road = doc.world().roads[index].clone();
        road.to = "nowhere".to_string();
        doc.set_road(index, road).unwrap();
        assert!(doc.save(&world_dir, None, &[]).is_err());
        assert!(doc.is_dirty());
        assert_eq!(
            std::fs::read_to_string(world_dir.join("roads.ron")).unwrap(),
            before
        );
    }

    /// Done when (roadmap step 21): a place and a road added in the forms
    /// are in the game, with no RON edited by hand.
    #[test]
    fn a_place_and_road_added_in_the_forms_load_in_the_game() {
        let dir = data_copy();
        let world_dir = dir.join("world");
        let people = read_people_dir(&dir.join("people")).unwrap();
        let factions = std::fs::read_to_string(dir.join("factions.ron")).unwrap();
        let mut doc =
            WorldDoc::new(parse_world_file(&read_world_dir(&world_dir).unwrap()).unwrap());
        let at = doc.new_place(Some(0));
        let mut place = doc.world().places[at].clone();
        place.key = "new-keep".to_string();
        place.name = "New Keep".to_string();
        doc.set_place(at, place, &[]).unwrap();
        // The road runs to where a new game starts, so the party can walk it.
        let road = doc.new_road(Some(at)).unwrap();
        let mut to_start = doc.world().roads[road].clone();
        to_start.to = doc.world().start.party_at.clone();
        doc.set_road(road, to_start).unwrap();
        doc.save(&world_dir, Some(&factions), &people).unwrap();

        let mut world = crate::load_game_world(world_dir.to_str().unwrap()).unwrap();
        let keep = world
            .find_place("new-keep")
            .expect("the new place is in the game");
        assert_eq!(world.place(keep).unwrap().name, "New Keep");
        let start = world.party_at;
        assert!(world
            .roads
            .iter()
            .any(|r| (r.a, r.b) == (keep, start) || (r.a, r.b) == (start, keep)));
        world
            .apply(varif_core::Command::Travel {
                to: keep,
                time: varif_core::GameMinutes::from_hours(24),
            })
            .expect("the party can set out on the new road");
    }
}
