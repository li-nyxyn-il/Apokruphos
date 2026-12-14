//! The people and quest files, built into the program for front ends that
//! have no files to read (the web build). Turned on by the `bundled`
//! feature; `build.rs` writes the slices from `data/people` and
//! `data/quests`.

/// Every `data/people/*.ron` file: (file stem, text), sorted by stem.
pub const PEOPLE: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/people.rs"));

/// Every `data/quests/*.ron` file: (file stem, text), sorted by stem.
pub const QUESTS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/quests.rs"));

/// [`PEOPLE`] as owned pairs, the form the loaders take.
pub fn people() -> Vec<(String, String)> {
    owned(PEOPLE)
}

/// [`QUESTS`] as owned pairs, the form the loaders take.
pub fn quests() -> Vec<(String, String)> {
    owned(QUESTS)
}

fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(key, text)| (key.to_string(), text.to_string()))
        .collect()
}
