//! The world data split into files.
//!
//! The world file (see [`crate::WorldFile`]) is kept in a folder, `data/world`,
//! as eight files that each hold one value: `start.ron`, `regions.ron`,
//! `places.ron`, `roads.ron`, `cast.ron` (the people), `dialogue.ron`,
//! `towns.ron` (the town grids) and `water.ron` (the rivers and lakes, which
//! a folder may leave out). Each keeps its own comments. They are joined into the text of one world file, with
//! [`read_world_dir`] at run time or with [`world_text!`](crate::world_text)
//! at compile time for builds that have no files to read (the web build and
//! the tests). Both give the same text, so everything that takes the text of
//! a world file reads the folder unchanged.
//!
//! The joined file enables RON's `implicit_some`, so an optional field may be
//! written without `Some(..)`. A part file must not carry `#![..]` lines of
//! its own: they are only allowed at the top of a document.

use std::io;
use std::path::Path;

use ron::extensions::Extensions;
use ron::ser::PrettyConfig;
use serde::Serialize;

use crate::data::WorldFile;

/// The one file a world folder may leave out: a world with no water in it.
const WATER: &str = "water.ron";

/// The files of a world folder, in the order they are joined.
pub const WORLD_FILES: [&str; 8] = [
    "start.ron",
    "regions.ron",
    "places.ron",
    "roads.ron",
    "cast.ron",
    "dialogue.ron",
    "towns.ron",
    WATER,
];

/// Joins the texts of the eight world files, at compile time, into the text
/// of one world file. Each argument must be a string literal or a macro that
/// gives one, such as `include_str!`. [`world_text_from_parts`] gives the
/// same text at run time.
#[macro_export]
macro_rules! world_text {
    ($start:expr, $regions:expr, $places:expr, $roads:expr, $cast:expr, $dialogue:expr, $towns:expr, $water:expr $(,)?) => {
        concat!(
            "#![enable(implicit_some)]\n(\n    start: ",
            $start,
            ",\n    regions: ",
            $regions,
            ",\n    places: ",
            $places,
            ",\n    roads: ",
            $roads,
            ",\n    people: ",
            $cast,
            ",\n    dialogue: ",
            $dialogue,
            ",\n    towns: ",
            $towns,
            ",\n    water: ",
            $water,
            ",\n)\n"
        )
    };
}

/// Joins the texts of the eight world files into the text of one world file,
/// exactly as [`world_text!`](crate::world_text) does at compile time.
#[allow(clippy::too_many_arguments)] // One for each file, as the macro has.
pub fn world_text_from_parts(
    start: &str,
    regions: &str,
    places: &str,
    roads: &str,
    cast: &str,
    dialogue: &str,
    towns: &str,
    water: &str,
) -> String {
    format!(
        "#![enable(implicit_some)]\n(\n    start: {start},\n    regions: {regions},\n    places: {places},\n    roads: {roads},\n    people: {cast},\n    dialogue: {dialogue},\n    towns: {towns},\n    water: {water},\n)\n"
    )
}

/// Reads the eight world files in `dir` and joins them into the text of one
/// world file. Line endings are read as `\n`. A missing or unreadable file
/// is an error that names it.
pub fn read_world_dir(dir: &Path) -> io::Result<String> {
    let mut parts = Vec::with_capacity(WORLD_FILES.len());
    for name in WORLD_FILES {
        let path = dir.join(name);
        let text = match std::fs::read_to_string(&path) {
            Err(error) if name == WATER && error.kind() == io::ErrorKind::NotFound => {
                "()".to_string()
            }
            read => read.map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            })?,
        };
        parts.push(text.replace("\r\n", "\n"));
    }
    Ok(world_text_from_parts(
        &parts[0], &parts[1], &parts[2], &parts[3], &parts[4], &parts[5], &parts[6], &parts[7],
    ))
}

/// The files of a world folder that the world editor writes: the regions,
/// the places, the roads, the town grids, and the rivers and lakes. The other parts are written by
/// hand or by other tools, and [`save_world_dir`] leaves them alone.
pub const EDITED_WORLD_FILES: [&str; 5] = [
    "regions.ron",
    "places.ron",
    "roads.ron",
    "towns.ron",
    WATER,
];

/// The text the world forms write for each of [`EDITED_WORLD_FILES`], without
/// the comments at the top of the file, by file name. Joined with the other
/// parts by [`world_text_from_parts`], it reads back to the same regions,
/// places and roads.
///
/// Each entry of a list starts on its own line. A place writes each field on
/// its own line and each site on one line; a road is one line unless it has
/// notes, crossings or a shape, and a shape writes each point on its own
/// line; a region writes each field on its own line; a town
/// grid writes each row of each layer, and each site, on its own line.
/// Optional and empty fields are left out.
pub fn world_part_texts(file: &WorldFile) -> [(&'static str, String); 5] {
    [
        ("regions.ron", list_text(&file.regions, |_| 1)),
        ("places.ron", list_text(&file.places, |_| 2)),
        (
            "roads.ron",
            list_text(&file.roads, |road| {
                if !road.shape.is_empty() {
                    2
                } else if road.notes.is_empty() && road.crossings.is_empty() {
                    0
                } else {
                    1
                }
            }),
        ),
        ("towns.ron", list_text(&file.towns, |_| 2)),
        (
            WATER,
            format!(
                "(\nrivers: {},\nlakes: {},\n)\n",
                list_text(&file.water.rivers, |_| 1).trim_end(),
                list_text(&file.water.lakes, |_| 1).trim_end(),
            ),
        ),
    ]
}

/// Writes into `dir` each of [`EDITED_WORLD_FILES`] whose value differs
/// between `before` and `after`, keeping the comments at the top of the file
/// as they are, and gives the names of the files written. A file whose value
/// is unchanged is not touched, so saving an unchanged world writes nothing.
///
/// A change to a part the editor does not write (the start, the cast or the
/// dialogue) is refused with [`io::ErrorKind::InvalidInput`]
/// before anything is written, rather than being lost.
pub fn save_world_dir(
    dir: &Path,
    before: &WorldFile,
    after: &WorldFile,
) -> io::Result<Vec<&'static str>> {
    let unwritten = [
        ("start", before.start != after.start),
        ("cast", before.people != after.people),
        ("dialogue", before.dialogue != after.dialogue),
    ];
    if let Some((part, _)) = unwritten.iter().find(|(_, changed)| *changed) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the world forms do not write the {part}, but it was changed"),
        ));
    }
    let changed = |name: &str| match name {
        "regions.ron" => before.regions != after.regions,
        "places.ron" => before.places != after.places,
        "roads.ron" => before.roads != after.roads,
        "towns.ron" => before.towns != after.towns,
        _ => before.water != after.water,
    };
    let mut written = Vec::new();
    for (name, body) in world_part_texts(after) {
        if !changed(name) {
            continue;
        }
        let path = dir.join(name);
        let old = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("{}: {error}", path.display()),
                ))
            }
        };
        let mut text = leading_comments(&old.replace("\r\n", "\n")).to_string();
        text.push_str(&body);
        if old.contains("\r\n") {
            text = text.replace('\n', "\r\n");
        }
        std::fs::write(&path, text).map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", path.display()))
        })?;
        written.push(name);
    }
    Ok(written)
}

/// The comment block at the top of a part file: every line up to the first
/// that is neither blank nor a `//` comment, each with its line ending.
fn leading_comments(text: &str) -> &str {
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("//") {
            break;
        }
        end += line.len();
    }
    &text[..end]
}

/// A list written one entry to a line or more, each entry pretty to the
/// depth `depth` gives it (0: all on one line).
fn list_text<T: Serialize>(items: &[T], depth: impl Fn(&T) -> usize) -> String {
    if items.is_empty() {
        return "[]\n".to_string();
    }
    let mut out = String::from("[\n");
    for item in items {
        let config = PrettyConfig::new()
            .depth_limit(depth(item))
            .extensions(Extensions::IMPLICIT_SOME);
        let text =
            ron::ser::to_string_pretty(item, config).expect("world data is always writable as RON");
        // RON escapes every `'` in a string, which it does not need to read
        // it back; the notes read better without. Every `'` comes out as
        // `\'`, so the only `\'` in the text are those escapes (an escaped
        // backslash before one is `\\\'`, and loses only its last escape).
        let text = text.replace("\\'", "'");
        for line in text.lines().filter(|line| !line.starts_with("#![")) {
            out.push_str("    ");
            out.push_str(line);
            out.push('\n');
        }
        out.pop();
        out.push_str(",\n");
    }
    out.push_str("]\n");
    out
}

/// The text of the world at `path`: a world folder is joined with
/// [`read_world_dir`], and any other file is read as it is (a whole world
/// file in one, as tests and older data use).
pub fn read_world_text(path: &Path) -> io::Result<String> {
    if path.is_dir() {
        read_world_dir(path)
    } else {
        std::fs::read_to_string(path)
    }
}
