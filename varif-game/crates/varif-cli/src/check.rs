//! `varif check-data [--strict] [data folder]`: loads the data the way the
//! game does and reports every problem, for agents and CI.
//!
//! The data folder (default `data`) holds the world folder `world/`, and
//! beside it `factions.ron`, `people/` and `map_layout.ron`, as the game reads
//! them. Errors are what the loader refuses; warnings are worth a look but do
//! not stop the game. The exit code is 1 on any error, and with `--strict` on
//! any warning too.

use std::path::Path;
use varif_core::{
    load_world_with_quests, map_layout_warnings, quest_warnings, read_factions_file,
    read_people_dir, read_quests_dir, read_world_dir, world_warnings,
};

/// The size of the map image the layout's pixels are on
/// (`umbara_roads_only.png`, see the header of `map_layout.ron`).
const MAP_WIDTH: u32 = 2770;
const MAP_HEIGHT: u32 = 2316;

/// What a check found, as messages ready to print.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Report {
    /// 1 when there is an error, or a warning under `strict`; otherwise 0.
    pub fn exit_code(&self, strict: bool) -> i32 {
        if !self.errors.is_empty() || (strict && !self.warnings.is_empty()) {
            1
        } else {
            0
        }
    }

    /// Errors, then warnings, one per line, then a count of each.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for error in &self.errors {
            text.push_str(&format!("error: {error}\n"));
        }
        for warning in &self.warnings {
            text.push_str(&format!("warning: {warning}\n"));
        }
        text.push_str(&format!(
            "{}, {}.\n",
            count(self.errors.len(), "error"),
            count(self.warnings.len(), "warning")
        ));
        text
    }
}

fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// Checks the data folder `dir` and reports what it finds. The loader stops
/// at its first error, so there is at most one error, and no warnings are
/// looked for until the data loads.
pub fn check_data(dir: &Path) -> Report {
    let mut report = Report::default();
    let world_dir = dir.join("world");
    let loaded = read_world_dir(&world_dir)
        .map_err(|e| e.to_string())
        .and_then(|text| {
            let factions =
                read_factions_file(&world_dir).map_err(|e| format!("factions.ron: {e}"))?;
            let people =
                read_people_dir(&dir.join("people")).map_err(|e| format!("people: {e}"))?;
            let quests =
                read_quests_dir(&dir.join("quests")).map_err(|e| format!("quests: {e}"))?;
            load_world_with_quests(&text, factions.as_deref(), &people, &quests)
                .map_err(|e| e.to_string())
        });
    let world = match loaded {
        Ok(world) => world,
        Err(error) => {
            report.errors.push(error);
            return report;
        }
    };
    report
        .warnings
        .extend(world_warnings(&world).iter().map(ToString::to_string));
    for quest in &world.quests {
        report.warnings.extend(
            quest_warnings(&world, quest)
                .into_iter()
                .map(|warning| format!("quest {}: {warning}", quest.key)),
        );
    }
    match std::fs::read_to_string(dir.join("map_layout.ron")) {
        Ok(layout) => match map_layout_warnings(&world, &layout, MAP_WIDTH, MAP_HEIGHT) {
            Ok(warnings) => report
                .warnings
                .extend(warnings.iter().map(ToString::to_string)),
            Err(error) => report.errors.push(error.to_string()),
        },
        Err(error) => report.warnings.push(format!("map_layout.ron: {error}")),
    }
    report
}

/// Runs `check-data` with the arguments after it, prints the report, and
/// returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let strict = args.iter().any(|a| a == "--strict");
    let dir = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map_or("data", String::as_str);
    let report = check_data(Path::new(dir));
    print!("{}", report.text());
    report.exit_code(strict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn data() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    #[test]
    fn the_real_data_has_no_errors() {
        let report = check_data(&data());
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.exit_code(false), 0);
    }

    #[test]
    fn strict_fails_on_warnings_and_plain_does_not() {
        let report = Report {
            errors: Vec::new(),
            warnings: vec!["a warning".to_string()],
        };
        assert_eq!(report.exit_code(false), 0);
        assert_eq!(report.exit_code(true), 1);
    }

    #[test]
    fn an_error_always_fails() {
        let report = Report {
            errors: vec!["an error".to_string()],
            warnings: Vec::new(),
        };
        assert_eq!(report.exit_code(false), 1);
    }

    #[test]
    fn a_folder_with_no_world_is_an_error() {
        let report = check_data(Path::new("no/such/folder"));
        assert_eq!(report.errors.len(), 1);
        assert!(
            report.errors[0].contains("start.ron"),
            "{:?}",
            report.errors
        );
    }

    #[test]
    fn the_report_lists_errors_then_warnings_then_a_summary() {
        let report = Report {
            errors: vec!["broken".to_string()],
            warnings: vec!["odd".to_string()],
        };
        assert_eq!(
            report.text(),
            "error: broken\nwarning: odd\n1 error, 1 warning.\n"
        );
    }
}
