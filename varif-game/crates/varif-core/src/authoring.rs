//! The authoring document and its edits (design, "Editor command layer" and
//! "Undo and redo as a command stack").
//!
//! Game commands change the world while playing. Edits change the document
//! while authoring. They are different types and never mix.
//!
//! An [`AuthoringDoc`] holds the data files as the editor reads and writes
//! them: the world file, the people files, the factions file and the map
//! layout. An [`EditOp`] changes it, and carries what it expects to find, so
//! its [`EditOp::inverse`] puts the document back exactly. A
//! [`History`] keeps the done and undone edits for undo and redo.
//!
//! Edits are structural. They do not check that a road's ends exist or that
//! a key is unique: the data checks ([`crate::check_world_file`] and the
//! others) do that, the same as for the game.

use std::collections::BTreeMap;

use crate::data::{
    parse_factions_file, parse_world_file, DataError, FactionsFile, PersonFile, RoadData,
    StartData, WorldFile,
};
use crate::region::Region;
use crate::town::TownGrid;
use crate::water::{LakeData, RiverData};
use crate::world::{Place, Site};

/// The data files being authored.
#[derive(Clone, Debug, PartialEq)]
pub struct AuthoringDoc {
    /// The world file joined from `data/world`: start, regions, places with
    /// their sites, roads, cast, general dialogue and town grids.
    pub world: WorldFile,
    /// The people files, `data/people/<key>.ron`, by key.
    pub people: BTreeMap<String, PersonFile>,
    /// The factions file, `data/factions.ron`, if there is one.
    pub factions: Option<FactionsFile>,
    /// The map layout, `data/map_layout.ron`: place key to map pixels.
    pub layout: BTreeMap<String, (i32, i32)>,
}

impl AuthoringDoc {
    /// Reads a document from the text of its files, with the parsers the
    /// game uses. Nothing is checked: a document may be mid-edit and wrong.
    /// `people` pairs each people file's key with its text.
    pub fn from_texts(
        world: &str,
        people: &[(String, String)],
        factions: Option<&str>,
        layout: Option<&str>,
    ) -> Result<AuthoringDoc, DataError> {
        let mut files = BTreeMap::new();
        for (file, text) in people {
            let person: PersonFile = ron::from_str(text).map_err(|e| DataError::PeopleFile {
                file: file.clone(),
                error: Box::new(DataError::Parse(e.to_string())),
            })?;
            if &person.key != file {
                return Err(DataError::FileKeyMismatch {
                    file: file.clone(),
                    key: person.key,
                });
            }
            if files.insert(person.key.clone(), person).is_some() {
                return Err(DataError::DuplicatePerson(file.clone()));
            }
        }
        let layout = match layout {
            Some(text) => {
                ron::from_str(text).map_err(|e| DataError::Parse(format!("the map layout: {e}")))?
            }
            None => BTreeMap::new(),
        };
        Ok(AuthoringDoc {
            world: parse_world_file(world)?,
            people: files,
            factions: factions.map(parse_factions_file).transpose()?,
            layout,
        })
    }

    /// Applies `op`, or refuses it and changes nothing.
    pub fn apply(&mut self, op: &EditOp) -> Result<(), EditError> {
        match op {
            EditOp::Places(op) => op.apply(&mut self.world.places),
            EditOp::Sites { place, op } => {
                let len = self.world.places.len();
                let place = self
                    .world
                    .places
                    .get_mut(*place)
                    .ok_or(EditError::OutOfRange { index: *place, len })?;
                op.apply(&mut place.sites)
            }
            EditOp::Roads(op) => op.apply(&mut self.world.roads),
            EditOp::Rivers(op) => op.apply(&mut self.world.water.rivers),
            EditOp::Lakes(op) => op.apply(&mut self.world.water.lakes),
            EditOp::Regions(op) => op.apply(&mut self.world.regions),
            EditOp::Towns(op) => op.apply(&mut self.world.towns),
            EditOp::Start { before, after } => {
                if self.world.start != *before {
                    return Err(EditError::Stale);
                }
                self.world.start = after.clone();
                Ok(())
            }
            EditOp::Layout {
                place,
                before,
                after,
            } => set_entry(&mut self.layout, place, before, after),
            EditOp::Person { key, before, after } => {
                let named = |file: &Option<PersonFile>| file.as_ref().is_none_or(|f| &f.key == key);
                if !named(before) || !named(after) {
                    return Err(EditError::KeyMismatch);
                }
                set_entry(&mut self.people, key, before, after)
            }
            EditOp::Factions { before, after } => {
                if self.factions != *before {
                    return Err(EditError::Stale);
                }
                self.factions = after.clone();
                Ok(())
            }
            EditOp::Group(ops) => {
                for (done, op) in ops.iter().enumerate() {
                    if let Err(error) = self.apply(op) {
                        // Put back what the group had done, last first. Each
                        // of those edits was just applied, so its inverse is
                        // sure to apply.
                        for op in ops[..done].iter().rev() {
                            self.apply(&op.inverse())
                                .expect("the inverse of an applied edit applies");
                        }
                        return Err(error);
                    }
                }
                Ok(())
            }
        }
    }
}

/// Sets `key` in `map` from `before` to `after`, where `None` is no entry.
fn set_entry<V: Clone + PartialEq>(
    map: &mut BTreeMap<String, V>,
    key: &str,
    before: &Option<V>,
    after: &Option<V>,
) -> Result<(), EditError> {
    if map.get(key) != before.as_ref() {
        return Err(EditError::Stale);
    }
    match after {
        Some(value) => map.insert(key.to_string(), value.clone()),
        None => map.remove(key),
    };
    Ok(())
}

/// One edit to an ordered table. Order is identity in the game (a place's
/// id is its index), so an edit says where a row goes.
#[derive(Clone, Debug, PartialEq)]
pub enum ListOp<T> {
    /// Put `item` at `index`, moving the rows after it down.
    Insert { index: usize, item: T },
    /// Take out `item`, which is at `index`.
    Remove { index: usize, item: T },
    /// Replace `before`, which is at `index`, with `after`.
    Set { index: usize, before: T, after: T },
}

impl<T: Clone + PartialEq> ListOp<T> {
    /// The edit that puts back what this one changed.
    pub fn inverse(&self) -> ListOp<T> {
        match self {
            ListOp::Insert { index, item } => ListOp::Remove {
                index: *index,
                item: item.clone(),
            },
            ListOp::Remove { index, item } => ListOp::Insert {
                index: *index,
                item: item.clone(),
            },
            ListOp::Set {
                index,
                before,
                after,
            } => ListOp::Set {
                index: *index,
                before: after.clone(),
                after: before.clone(),
            },
        }
    }

    /// Applies this edit to `list`, or refuses it and changes nothing.
    fn apply(&self, list: &mut Vec<T>) -> Result<(), EditError> {
        let len = list.len();
        let out_of_range = |index: usize| EditError::OutOfRange { index, len };
        match self {
            ListOp::Insert { index, item } => {
                if *index > len {
                    return Err(out_of_range(*index));
                }
                list.insert(*index, item.clone());
            }
            ListOp::Remove { index, item } => {
                if list.get(*index).ok_or(out_of_range(*index))? != item {
                    return Err(EditError::Stale);
                }
                list.remove(*index);
            }
            ListOp::Set {
                index,
                before,
                after,
            } => {
                let row = list.get_mut(*index).ok_or(out_of_range(*index))?;
                if row != before {
                    return Err(EditError::Stale);
                }
                *row = after.clone();
            }
        }
        Ok(())
    }
}

/// One edit to the document.
///
/// The people-file and place variants are much larger than the rest. Edits
/// are made by hand, one at a time, so a history holds hundreds, not
/// millions: plain values keep every edit simple to build and read.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum EditOp {
    Places(ListOp<Place>),
    /// An edit to the sites of the place at index `place`.
    Sites {
        place: usize,
        op: ListOp<Site>,
    },
    Roads(ListOp<RoadData>),
    Rivers(ListOp<RiverData>),
    Lakes(ListOp<LakeData>),
    Regions(ListOp<Region>),
    Towns(ListOp<TownGrid>),
    Start {
        before: StartData,
        after: StartData,
    },
    /// Place, move or take away a place's spot on the strategic map.
    Layout {
        place: String,
        before: Option<(i32, i32)>,
        after: Option<(i32, i32)>,
    },
    /// Add, change or take away the people file with this key.
    Person {
        key: String,
        before: Option<PersonFile>,
        after: Option<PersonFile>,
    },
    /// Add, change or take away the factions file.
    Factions {
        before: Option<FactionsFile>,
        after: Option<FactionsFile>,
    },
    /// Edits that undo and redo as one: a drag, a paste, a rename with the
    /// fix-ups it needs. Applied in order, all or none.
    Group(Vec<EditOp>),
}

impl EditOp {
    /// The edit that puts back what this one changed.
    pub fn inverse(&self) -> EditOp {
        match self {
            EditOp::Places(op) => EditOp::Places(op.inverse()),
            EditOp::Sites { place, op } => EditOp::Sites {
                place: *place,
                op: op.inverse(),
            },
            EditOp::Roads(op) => EditOp::Roads(op.inverse()),
            EditOp::Rivers(op) => EditOp::Rivers(op.inverse()),
            EditOp::Lakes(op) => EditOp::Lakes(op.inverse()),
            EditOp::Regions(op) => EditOp::Regions(op.inverse()),
            EditOp::Towns(op) => EditOp::Towns(op.inverse()),
            EditOp::Start { before, after } => EditOp::Start {
                before: after.clone(),
                after: before.clone(),
            },
            EditOp::Layout {
                place,
                before,
                after,
            } => EditOp::Layout {
                place: place.clone(),
                before: *after,
                after: *before,
            },
            EditOp::Person { key, before, after } => EditOp::Person {
                key: key.clone(),
                before: after.clone(),
                after: before.clone(),
            },
            EditOp::Factions { before, after } => EditOp::Factions {
                before: after.clone(),
                after: before.clone(),
            },
            EditOp::Group(ops) => EditOp::Group(ops.iter().rev().map(EditOp::inverse).collect()),
        }
    }
}

/// Why an edit was refused. A refused edit changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The table has no row at this index.
    OutOfRange { index: usize, len: usize },
    /// The document does not hold what the edit expects to find there: it
    /// was made against another state of the document.
    Stale,
    /// A people file's key is not the key the edit names.
    KeyMismatch,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::OutOfRange { index, len } => {
                write!(f, "there is no row {index} in a table of {len}")
            }
            EditError::Stale => write!(f, "the document has changed since this edit was made"),
            EditError::KeyMismatch => write!(f, "the people file's key is not the one named"),
        }
    }
}

impl std::error::Error for EditError {}

/// The done and undone edits of a document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    done: Vec<EditOp>,
    undone: Vec<EditOp>,
    open: Option<Vec<EditOp>>,
}

impl History {
    pub fn new() -> History {
        History::default()
    }

    /// Applies `op` to `doc` and records it, or refuses it and records
    /// nothing. A new edit clears what could be redone.
    pub fn apply(&mut self, doc: &mut AuthoringDoc, op: EditOp) -> Result<(), EditError> {
        doc.apply(&op)?;
        match &mut self.open {
            Some(group) => group.push(op),
            None => self.done.push(op),
        }
        self.undone.clear();
        Ok(())
    }

    /// Puts back the last step. `Ok(false)` when there is nothing to undo.
    /// An open group is closed first, so it is undone whole. If `doc` was
    /// changed behind the history's back, the undo is refused, nothing
    /// changes, and the step stays to try again.
    pub fn undo(&mut self, doc: &mut AuthoringDoc) -> Result<bool, EditError> {
        self.close_group();
        let Some(op) = self.done.last() else {
            return Ok(false);
        };
        doc.apply(&op.inverse())?;
        let op = self.done.pop().expect("there is a last step");
        self.undone.push(op);
        Ok(true)
    }

    /// Does again the last step undone. `Ok(false)` when there is none.
    pub fn redo(&mut self, doc: &mut AuthoringDoc) -> Result<bool, EditError> {
        self.close_group();
        let Some(op) = self.undone.last() else {
            return Ok(false);
        };
        doc.apply(op)?;
        let op = self.undone.pop().expect("there is a last step undone");
        self.done.push(op);
        Ok(true)
    }

    /// Starts collecting edits into one undo step, as a drag does on press.
    /// The edits still apply as they come. Opening a group already open
    /// changes nothing.
    pub fn open_group(&mut self) {
        self.open.get_or_insert_with(Vec::new);
    }

    /// Ends the step [`History::open_group`] began, as a drag does on
    /// release. A group with no edits records nothing, and one with a
    /// single edit records that edit.
    pub fn close_group(&mut self) {
        let Some(mut ops) = self.open.take() else {
            return;
        };
        match ops.len() {
            0 => {}
            1 => self.done.push(ops.remove(0)),
            _ => self.done.push(EditOp::Group(ops)),
        }
    }

    /// True while a group is open.
    pub fn in_group(&self) -> bool {
        self.open.is_some()
    }

    /// True when there is a step to undo, an open group included.
    pub fn can_undo(&self) -> bool {
        !self.done.is_empty() || self.open.as_ref().is_some_and(|ops| !ops.is_empty())
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }
}
