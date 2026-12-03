//! The world data split into files.
//!
//! The world file (see [`crate::WorldFile`]) is kept in a folder, `data/world`,
//! as seven files that each hold one value: `start.ron`, `regions.ron`,
//! `places.ron`, `roads.ron`, `cast.ron` (the people), `dialogue.ron` and
//! `towns.ron` (the town grids). Each keeps its own
//! comments. They are joined into the text of one world file, with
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

/// The files of a world folder, in the order they are joined.
pub const WORLD_FILES: [&str; 7] = [
    "start.ron",
    "regions.ron",
    "places.ron",
    "roads.ron",
    "cast.ron",
    "dialogue.ron",
    "towns.ron",
];

/// Joins the texts of the seven world files, at compile time, into the text
/// of one world file. Each argument must be a string literal or a macro that
/// gives one, such as `include_str!`. [`world_text_from_parts`] gives the
/// same text at run time.
#[macro_export]
macro_rules! world_text {
    ($start:expr, $regions:expr, $places:expr, $roads:expr, $cast:expr, $dialogue:expr, $towns:expr $(,)?) => {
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
            ",\n)\n"
        )
    };
}

/// Joins the texts of the seven world files into the text of one world file,
/// exactly as [`world_text!`](crate::world_text) does at compile time.
pub fn world_text_from_parts(
    start: &str,
    regions: &str,
    places: &str,
    roads: &str,
    cast: &str,
    dialogue: &str,
    towns: &str,
) -> String {
    format!(
        "#![enable(implicit_some)]\n(\n    start: {start},\n    regions: {regions},\n    places: {places},\n    roads: {roads},\n    people: {cast},\n    dialogue: {dialogue},\n    towns: {towns},\n)\n"
    )
}

/// Reads the seven world files in `dir` and joins them into the text of one
/// world file. Line endings are read as `\n`. A missing or unreadable file
/// is an error that names it.
pub fn read_world_dir(dir: &Path) -> io::Result<String> {
    let mut parts = Vec::with_capacity(WORLD_FILES.len());
    for name in WORLD_FILES {
        let path = dir.join(name);
        let text = std::fs::read_to_string(&path).map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", path.display()))
        })?;
        parts.push(text.replace("\r\n", "\n"));
    }
    Ok(world_text_from_parts(
        &parts[0], &parts[1], &parts[2], &parts[3], &parts[4], &parts[5], &parts[6],
    ))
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
