//! `varif gen-npcs --place <key> [options]`: makes a batch of NPCs with the
//! NPC generator (crates/varif-gen) and prints them as people files, or
//! writes them into a folder with `--out`. The batch report goes to stderr.
//!
//! The world is loaded first, so the place is checked, its region is the
//! default, everyone is put at one of its sites when it has any, and no
//! generated name or key repeats one already in the cast, the people files
//! or the `--out` folder.

use std::path::{Path, PathBuf};
use varif_core::{
    load_world_with_quests, read_factions_file, read_people_dir, read_quests_dir, read_world_dir,
    Blood, FactionId, Sex, World,
};
use varif_gen::npc::{
    batch_text, generate, parse_npc_data, report_text, write_batch, Marital, OnExhaust, Params,
    Registry, Standing, MAX_COUNT, NPC_DATA_FILE,
};

const USAGE: &str = "\
Usage: varif gen-npcs --place <key> [options]

Makes a batch of NPCs who live at a place, and prints them as people files.
The same seed and options make the same batch, as long as the same people are
in the game: nobody new takes a name or key that someone already has.

  --place <key>        where they live (required)
  --site <key>         one site of the place for everyone; left out, each
                       goes to a site that suits their role
  --region <key>       where their names and Lines come from; the place's
                       region when left out
  --count <n>          how many, 1 to 1000 (10)
  --seed <n>           the seed (192)
  --language <tongue>  their first tongue: Aphlian, Maphlian, Shentz,
                       OldShentz, Ptormyk, Vinhili, Yhlgori, Ecumene,
                       Koloudian or Kamloran (the region's)
  --also <tongue>      a further tongue; repeat for more
  --standing <s>       line, commoner or any (any)
  --sex <s>            female, male or any (any)
  --marital <m>        unmarried, married or any, for Line members (any)
  --age <min>-<max>    ages, both included (18-60)
  --blood <b>          only Red, until the blood rules exist (Red)
  --akstada <card>     a birth sign, such as Raven or WillowMan, or any (any)
  --faction <key>      a primary faction for everyone
  --role <key>         a role for every commoner, from the data file
  --attitude <a>-<b>   attitude toward the player, 0 to 100 (50-50)
  --prefix <text>      the start of every key (gen)
  --topics <n>         topic lines each, at most (2)
  --line-chance <n>    chance out of 100 of a Line member (40)
  --stop-on-exhaust    end the batch when a name pool runs out, rather
                       than repeat a name
  --out <folder>       write one file per NPC there (data/people to add
                       them to the game); refuses to overwrite
  --data <folder>      the data folder (data)";

/// Runs the command with the arguments after `gen-npcs`, and returns the
/// exit code.
pub fn run(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("gen-npcs: {error}");
            if error.starts_with("usage") || error.contains("--") {
                eprintln!("\n{USAGE}");
            }
            1
        }
    }
}

/// The options as given, before the world is read.
#[derive(Default)]
struct Options {
    place: Option<String>,
    region: Option<String>,
    out: Option<PathBuf>,
    data: Option<PathBuf>,
    /// Every other option, applied to the params once they exist.
    rest: Vec<(String, String)>,
    stop: bool,
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            println!("{USAGE}");
            std::process::exit(0);
        }
        if flag == "--stop-on-exhaust" {
            options.stop = true;
            continue;
        }
        if !flag.starts_with("--") {
            return Err(format!("usage: {flag} is not an option"));
        }
        let value = args
            .next()
            .ok_or_else(|| format!("{flag} needs a value"))?
            .clone();
        match flag.as_str() {
            "--place" => options.place = Some(value),
            "--region" => options.region = Some(value),
            "--out" => options.out = Some(PathBuf::from(value)),
            "--data" => options.data = Some(PathBuf::from(value)),
            _ => options.rest.push((flag.clone(), value)),
        }
    }
    Ok(options)
}

fn run_inner(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let place_key = options.place.clone().ok_or("usage: --place is required")?;
    let data_dir = options
        .data
        .clone()
        .unwrap_or_else(|| PathBuf::from("data"));
    let world = load_world(&data_dir)?;
    let gen_path = data_dir.join(NPC_DATA_FILE);
    let gen_text =
        std::fs::read_to_string(&gen_path).map_err(|e| format!("{}: {e}", gen_path.display()))?;
    let data = parse_npc_data(&gen_text).map_err(|e| format!("{}: {e}", gen_path.display()))?;

    let mut params = Params::for_place(&world, &place_key, options.region.as_deref()).map_err(
        |e| match &options.region {
            None if e.contains("has no region") => format!("{e}; name a region with --region"),
            _ => e,
        },
    )?;
    let region = params.region.clone();
    let place = &world.places[world.find_place(&place_key).expect("just found").index()];
    let place_region = place.region.as_ref().map(|r| r.key().to_string());
    if options.stop {
        params.on_exhaust = OnExhaust::Stop;
    }
    for (flag, value) in &options.rest {
        apply(&mut params, flag, value)?;
    }
    if let Some(site) = &params.site {
        if !place.sites.iter().any(|s| &s.key == site) {
            let keys: Vec<_> = place.sites.iter().map(|s| s.key.as_str()).collect();
            return Err(format!(
                "{} has no site {site}; its sites are: {}",
                place.name,
                if keys.is_empty() {
                    "none".to_string()
                } else {
                    keys.join(", ")
                }
            ));
        }
    }
    if let Some(faction) = &params.faction {
        if world.faction(&FactionId::new(faction.clone())).is_none() {
            return Err(format!("no faction has the key {faction}"));
        }
    }

    // Everyone in the game, and in the folder being written to, keeps their
    // name and key.
    let mut registry = Registry::read(&data_dir.join("people"))?;
    registry.add_world(&world);
    if let Some(out) = &options.out {
        registry.merge(Registry::read(out)?);
    }
    let batch = generate(&data, &params, &registry).map_err(|e| e.to_string())?;
    let mut report = report_text(&batch.report);
    if place_region.as_deref().is_some_and(|r| r != region) {
        report.push_str(&format!(
            "warning: {} is in {}, and the batch's names come from {region}\n",
            place.name,
            place_region.unwrap_or_default()
        ));
    }
    match &options.out {
        Some(dir) => {
            let paths = write_batch(&batch, dir)?;
            for path in &paths {
                eprintln!("wrote {}", path.display());
            }
        }
        None => print!("{}", batch_text(&batch)),
    }
    eprint!("{report}");
    Ok(())
}

fn load_world(dir: &Path) -> Result<World, String> {
    let world_dir = dir.join("world");
    let text = read_world_dir(&world_dir).map_err(|e| format!("{}: {e}", world_dir.display()))?;
    let factions = read_factions_file(&world_dir).map_err(|e| format!("factions.ron: {e}"))?;
    let people = read_people_dir(&dir.join("people")).map_err(|e| format!("people: {e}"))?;
    let quests = read_quests_dir(&dir.join("quests")).map_err(|e| format!("quests: {e}"))?;
    load_world_with_quests(&text, factions.as_deref(), &people, &quests).map_err(|e| e.to_string())
}

/// Sets one option on the params.
fn apply(params: &mut Params, flag: &str, value: &str) -> Result<(), String> {
    let bad = || format!("{flag} does not take {value:?}");
    let any = value.eq_ignore_ascii_case("any");
    match flag {
        "--site" => params.site = Some(value.to_string()),
        "--count" => {
            params.count = value.parse().map_err(|_| bad())?;
            if params.count == 0 || params.count > MAX_COUNT {
                return Err(bad());
            }
        }
        "--seed" => params.seed = value.parse().map_err(|_| bad())?,
        "--language" => params.language = Some(variant(value).ok_or_else(bad)?),
        "--also" => params.also.push(variant(value).ok_or_else(bad)?),
        "--standing" => {
            params.standing = match value {
                "any" => None,
                "line" => Some(Standing::Line),
                "commoner" => Some(Standing::Commoner),
                _ => return Err(bad()),
            }
        }
        "--sex" => {
            params.sex = match value {
                "any" => None,
                "female" => Some(Sex::Female),
                "male" => Some(Sex::Male),
                _ => return Err(bad()),
            }
        }
        "--marital" => {
            params.marital = match value {
                "any" => None,
                "unmarried" => Some(Marital::Unmarried),
                "married" => Some(Marital::Married),
                _ => return Err(bad()),
            }
        }
        "--age" => params.age = range(value).ok_or_else(bad)?,
        "--attitude" => params.attitude = range(value).ok_or_else(bad)?,
        "--blood" => {
            // Casimir, 21 Dec 2026 (NPC-06): only Red blood until the blood
            // rules are designed.
            if value != "Red" {
                return Err(format!("{}; only Red until the blood rules exist", bad()));
            }
            params.blood = Some(Blood::Red);
        }
        "--akstada" => {
            params.akstada = if any {
                None
            } else {
                Some(variant(value).ok_or_else(bad)?)
            }
        }
        "--faction" => params.faction = Some(value.to_string()),
        "--role" => params.role = Some(value.to_string()),
        "--prefix" => params.key_prefix = value.to_string(),
        "--topics" => params.topics = value.parse().map_err(|_| bad())?,
        "--line-chance" => params.line_chance = value.parse().map_err(|_| bad())?,
        _ => return Err(format!("usage: {flag} is not an option")),
    }
    Ok(())
}

/// An enum variant of varif-core by its Rust name, such as `Ptormyk` or
/// `WillowMan`, read the way the data files read it.
fn variant<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    ron::from_str(name).ok()
}

/// `18-60` as (18, 60).
fn range(text: &str) -> Option<(u32, u32)> {
    let (a, b) = text.split_once('-')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use varif_core::{Akstada, Tongue};

    fn data_dir() -> String {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data")
            .display()
            .to_string()
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn options_read_into_params() {
        let mut params = Params::new("shentzlia", "yhlgrym");
        apply(&mut params, "--language", "Ptormyk").unwrap();
        apply(&mut params, "--akstada", "WillowMan").unwrap();
        apply(&mut params, "--age", "20-30").unwrap();
        apply(&mut params, "--blood", "Red").unwrap();
        assert_eq!(params.language, Some(Tongue::Ptormyk));
        assert_eq!(params.akstada, Some(Akstada::WillowMan));
        assert_eq!(params.age, (20, 30));
        assert_eq!(params.blood, Some(Blood::Red));
        // Only Red until the blood rules exist (NPC-06, decided 21 Dec 2026).
        for blood in ["Blue", "Black", "any"] {
            let error = apply(&mut params, "--blood", blood).unwrap_err();
            assert!(error.contains("only Red"), "{error}");
        }
        assert!(apply(&mut params, "--language", "Klingon").is_err());
        assert!(apply(&mut params, "--count", "0").is_err());
        assert!(apply(&mut params, "--sex", "other").is_err());
    }

    /// The text of every file in `dir`, by path.
    fn files(dir: &Path) -> std::collections::BTreeMap<PathBuf, String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .map(|path| (path.clone(), std::fs::read_to_string(path).unwrap()))
            .collect()
    }

    #[test]
    fn a_second_batch_with_the_same_seed_adds_new_people_and_overwrites_nobody() {
        let out = std::env::temp_dir().join(format!("varif-gen-npcs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let out_arg = out.display().to_string();
        let run_it = || {
            run_inner(&args(&[
                "--place",
                "yhlgrym",
                "--count",
                "3",
                "--data",
                &data_dir(),
                "--out",
                &out_arg,
            ]))
        };
        run_it().unwrap();
        let first = files(&out);
        assert_eq!(first.len(), 3);
        // Every one names a site of Yhlgrym, so the game will load them.
        for text in first.values() {
            assert!(text.contains("site: Some("), "{text}");
        }

        run_it().unwrap();
        let both = files(&out);
        assert_eq!(both.len(), 6);
        for (path, text) in &first {
            assert_eq!(&both[path], text, "{} changed", path.display());
        }
        let names: std::collections::BTreeSet<_> = both
            .values()
            .map(|text| ron::from_str::<varif_core::PersonFile>(text).unwrap().name)
            .collect();
        assert_eq!(names.len(), 6);
        std::fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    fn a_place_that_is_not_there_is_refused() {
        let error = run_inner(&args(&["--place", "atlantis", "--data", &data_dir()])).unwrap_err();
        assert!(error.contains("atlantis"));
        let error = run_inner(&args(&["--data", &data_dir()])).unwrap_err();
        assert!(error.contains("--place"));
    }
}
