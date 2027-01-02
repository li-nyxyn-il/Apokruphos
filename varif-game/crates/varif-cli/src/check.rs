//! `varif check-data [--strict] [data folder]`: loads the data the way the
//! game does and reports every problem, for agents and CI.
//!
//! The data folder (default `data`) holds the world folder `world/`, and
//! beside it `factions.ron`, `people/` and `map_layout.ron`, as the game reads
//! them, `trade.ron` for the goods and merchants, `gather.ron` for
//! what the wild gives, `leaguestones.ron` for the stones and what is carved
//! on them, `idles.ron` for what people
//! do in between, `camp/` for the fireside talks,
//! `mourning.ron` for what the company says of its dead, `gen/npcs.ron` for the NPC
//! generator and `render/` for the view's light, materials, constellations
//! and audio. Errors are what the loader refuses; warnings are worth a
//! look but do not stop the game. The exit code is 1 on any error, and with
//! `--strict` on any warning too.

use std::collections::BTreeSet;
use std::path::Path;
use varif_core::combat::live::{CombatRules, COMBAT_FILE};
use varif_core::{
    audio_asset_problems, audio_situation_problems, audio_world_problems, edits_file_stem,
    height_base, load_world_with_quests, map_layout_warnings, parse_audio, parse_constellations,
    parse_greenery, parse_lighting, parse_materials, parse_models, parse_terrain_textures,
    parse_transitions, parse_world_file, quest_warnings, read_factions_file, read_people_dir,
    read_quests_dir, read_world_dir, road_shape_warnings, stamp_problems, towns_on_ground,
    world_warnings, Arms, BiomeTable, Climates, GatherBook, IdlePool, LeaguestoneBook,
    MourningWords, ScatterTable, TalkPool, TerrainEdits, TextBook, TradeBook, WorldMaps, ARMS_FILE,
    AUDIO_FILE, CHECK_SEEDS, CONSTELLATIONS_FILE, DEFAULT_LIGHTING, EDITS_DIR, GATHER_FILE,
    GREENERY_FILE, IDLES_FILE, LEAGUESTONES_FILE, LIGHTING_DIR, MAP_HEIGHT, MAP_WIDTH,
    MATERIALS_FILE, MODELS_FILE, MOURNING_FILE, SCATTER_TABLE, STREAMS_FILE, TALKS_DIR,
    TERRAIN_TEXTURES_FILE, TEXTS_FILE, TRADE_FILE, TRANSITIONS_FILE, WEATHER_FILE,
};

/// What a check found, as messages ready to print.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// What may be meant, or is waiting on other work: printed, and never a
    /// failure.
    pub notes: Vec<String>,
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

    /// Errors, then warnings, then notes, one per line, then a count of each.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for error in &self.errors {
            text.push_str(&format!("error: {error}\n"));
        }
        for warning in &self.warnings {
            text.push_str(&format!("warning: {warning}\n"));
        }
        for note in &self.notes {
            text.push_str(&format!("note: {note}\n"));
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
    let text = read_world_dir(&world_dir).map_err(|e| e.to_string());
    let loaded = text.clone().and_then(|text| {
        let factions = read_factions_file(&world_dir).map_err(|e| format!("factions.ron: {e}"))?;
        let people = read_people_dir(&dir.join("people")).map_err(|e| format!("people: {e}"))?;
        let quests = read_quests_dir(&dir.join("quests")).map_err(|e| format!("quests: {e}"))?;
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
    let layout = std::fs::read_to_string(dir.join("map_layout.ron"));
    match &layout {
        Ok(layout) => match map_layout_warnings(&world, layout, MAP_WIDTH, MAP_HEIGHT) {
            Ok(warnings) => report
                .warnings
                .extend(warnings.iter().map(ToString::to_string)),
            Err(error) => report.errors.push(error.to_string()),
        },
        Err(error) => report.warnings.push(format!("map_layout.ron: {error}")),
    }
    // The roads' shapes: their lengths against their leagues, and their ends
    // against the map layout (a layout that cannot be read is reported above).
    let file = text.ok().and_then(|text| parse_world_file(&text).ok());
    if let Some(file) = &file {
        let layout = layout.as_deref().ok();
        let warnings = road_shape_warnings(&file.roads, layout)
            .or_else(|_| road_shape_warnings(&file.roads, None));
        if let Ok(warnings) = warnings {
            report
                .warnings
                .extend(warnings.iter().map(ToString::to_string));
        }
    }
    check_world_files(&world_dir, &world, &mut report);
    check_trade_files(dir, &world, &mut report);
    // The leaguestones with something to read, where the data has them.
    let mut stones: Option<LeaguestoneBook> = None;
    let leaguestones = dir.join(LEAGUESTONES_FILE);
    if leaguestones.exists() {
        let read = std::fs::read_to_string(&leaguestones).map_err(|e| e.to_string());
        match read.and_then(|text| LeaguestoneBook::parse(&text)) {
            Err(error) => report.errors.push(format!("{LEAGUESTONES_FILE}: {error}")),
            Ok(book) => stones = Some(book),
        }
    }
    if let (Some(book), Some(file)) = (&stones, &file) {
        let problems = book.problems(file).into_iter();
        let named = problems.map(|problem| format!("{LEAGUESTONES_FILE}: {problem}"));
        report.errors.extend(named);
    }
    check_more_files(dir, &world, &mut report);
    // The height and biome maps, where the data has them, and the town
    // stamps on the ground they generate (C2 step 31): the gate check rerun
    // on a few seeds.
    let maps_dir = world_dir.join("maps");
    let mut biome_table: Option<BiomeTable> = None;
    if maps_dir.is_dir() {
        match WorldMaps::read(&maps_dir) {
            Err(error) => report.errors.push(format!("world/maps: {error}")),
            Ok(maps) => {
                biome_table = Some(maps.table.clone());
                for key in stones.iter().flat_map(|book| book.strayed(&maps.height)) {
                    report.notes.push(format!(
                        "{LEAGUESTONES_FILE}: the ground still rises at the edge of the circle \"{key}\" is looked for in; move `near` to its peak"
                    ));
                }
                // The scatter table (C2 step 32), where the maps have one.
                if maps_dir.join(SCATTER_TABLE).exists() {
                    if let Err(error) = ScatterTable::read(&maps_dir, &maps.table) {
                        report.errors.push(format!("world/maps: {error}"));
                    }
                }
                // The terrain edits (Pixel Vista step 67), where there are
                // any: they must read, and each one's base should still be
                // today's height map. The stamp check below stands on the
                // edited ground, as the game does.
                let maps = match TerrainEdits::read(&world_dir.join(EDITS_DIR), &maps.table) {
                    Err(error) => {
                        report.errors.push(format!("world/{EDITS_DIR}: {error}"));
                        maps
                    }
                    Ok(edits) => {
                        report
                            .warnings
                            .extend(edit_base_warnings(&maps_dir, &edits));
                        maps.with_edits(edits)
                    }
                };
                report.warnings.extend(streams_warning(&maps_dir, &maps));
                if let Some(file) = &file {
                    let maps = maps.with_world(file);
                    let mut problems: Vec<String> = Vec::new();
                    for seed in CHECK_SEEDS {
                        for problem in stamp_problems(seed, file, &maps) {
                            let line = problem.to_string();
                            if !problems.contains(&line) {
                                problems.push(line);
                            }
                        }
                    }
                    report.warnings.extend(problems);
                    let now = towns_on_ground(file, &maps);
                    let behind = now.iter().zip(&file.towns).filter(|(now, was)| now != was);
                    report.errors.extend(behind.map(|(town, _)| {
                        format!(
                            "world/towns.ron: the ground under \"{}\" has changed; save it in \
                             the editor, or run `cargo run --release -- town-ground`",
                            town.place
                        )
                    }));
                }
            }
        }
    }
    let assets_root = dir
        .parent()
        .map(|parent| parent.join("assets"))
        .filter(|assets| assets.is_dir());
    let textures_dir = assets_root.as_ref().map(|assets| assets.join("textures"));
    report.errors.extend(greenery_problems(
        &dir.join(GREENERY_FILE),
        biome_table.as_ref(),
    ));
    report.errors.extend(terrain_textures_problems(
        &dir.join(TERRAIN_TEXTURES_FILE),
        biome_table.as_ref(),
        textures_dir.as_deref(),
    ));
    report
        .errors
        .extend(transitions_problems(&dir, biome_table.as_ref()));
    report.errors.extend(audio_problems(
        &dir.join(AUDIO_FILE),
        assets_root.as_deref(),
        biome_table.as_ref(),
        Some(&world),
    ));
    report.errors.extend(models_problems(
        &dir.join(MODELS_FILE),
        assets_root.as_deref(),
    ));
    report
}

/// The visual weather's climates, where the data has them, against the
/// world's regions.
fn check_world_files(world_dir: &Path, world: &varif_core::World, report: &mut Report) {
    // The climates of the visual weather (Pixel Vista step 60), where the
    // data has them, and every region's climate among them.
    let weather = world_dir.join(WEATHER_FILE);
    if weather.exists() {
        match std::fs::read_to_string(&weather)
            .map_err(|e| format!("{WEATHER_FILE}: {e}"))
            .and_then(|text| Climates::parse(&text).map_err(|e| e.to_string()))
            .and_then(|climates| {
                climates
                    .check_regions(&world.regions)
                    .map_err(|e| e.to_string())
            }) {
            Ok(()) => {}
            Err(error) => report.errors.push(error),
        }
    }
}

/// The goods, prices and merchants, and what the wild gives.
fn check_trade_files(dir: &Path, world: &varif_core::World, report: &mut Report) {
    // The goods, prices and merchants, where the data has them.
    let trade = dir.join(TRADE_FILE);
    if trade.exists() {
        match std::fs::read_to_string(&trade)
            .map_err(|e| e.to_string())
            .and_then(|text| TradeBook::parse(&text))
        {
            Err(error) => report.errors.push(format!("{TRADE_FILE}: {error}")),
            Ok(book) => report.errors.extend(
                book.problems(world)
                    .into_iter()
                    .map(|problem| format!("{TRADE_FILE}: {problem}")),
            ),
        }
    }
    // What the wild gives, where the data has it: each prop is a scattered one.
    let gather = dir.join(GATHER_FILE);
    if gather.exists() {
        let read = std::fs::read_to_string(&gather).map_err(|e| e.to_string());
        let maps = dir.join("world/maps");
        let table = std::fs::read_to_string(maps.join("biome_table.ron"))
            .ok()
            .and_then(|text| BiomeTable::from_text(&text).ok())
            .and_then(|biomes| ScatterTable::read(&maps, &biomes).ok());
        match read.and_then(|text| GatherBook::parse(&text)) {
            Err(error) => report.errors.push(format!("{GATHER_FILE}: {error}")),
            Ok(book) => {
                for prop in book.props() {
                    if table.as_ref().is_some_and(|t| t.find(prop).is_none()) {
                        let error = format!("{GATHER_FILE}: no prop has the key \"{prop}\"");
                        report.errors.push(error);
                    }
                }
            }
        }
    }
}

/// The optional files read beside the world: what people do and say, arms,
/// fights, texts, the NPC generator's data and the view's own files.
fn check_more_files(dir: &Path, world: &varif_core::World, report: &mut Report) {
    // What people do while they stay in one place, where the data has it.
    let idles = dir.join(IDLES_FILE);
    if idles.exists() {
        let read = std::fs::read_to_string(&idles).map_err(|e| e.to_string());
        let problems = match read.and_then(|text| IdlePool::parse(&text)) {
            Err(error) => vec![error],
            Ok(pool) => pool.problems(world),
        };
        let named = problems.iter().map(|p| format!("{IDLES_FILE}: {p}"));
        report.errors.extend(named);
    }
    // The fireside talks, where the data has them.
    match read_quests_dir(&dir.join(TALKS_DIR))
        .map_err(|e| e.to_string())
        .and_then(|files| TalkPool::parse(&files))
    {
        Err(error) => report.errors.push(format!("{TALKS_DIR}: {error}")),
        Ok(pool) => {
            let problems = pool.problems(world).into_iter();
            report
                .errors
                .extend(problems.map(|p| format!("{TALKS_DIR}: {p}")));
        }
    }
    // What the company says of its dead, where the data has it.
    let mourning = dir.join(MOURNING_FILE);
    if mourning.exists() {
        let read = std::fs::read_to_string(&mourning).map_err(|e| e.to_string());
        let problems = match read.and_then(|text| MourningWords::parse(&text)) {
            Err(error) => vec![error],
            Ok(words) => words.problems(world),
        };
        let named = problems.iter().map(|p| format!("{MOURNING_FILE}: {p}"));
        report.errors.extend(named);
    }
    // Who carries which weapon, where the data says.
    let arms = dir.join(ARMS_FILE);
    if arms.exists() {
        let read = std::fs::read_to_string(&arms).map_err(|e| e.to_string());
        match read.and_then(|text| Arms::parse(&text)) {
            Err(error) => report.errors.push(format!("{ARMS_FILE}: {error}")),
            Ok(arms) => {
                let problems = arms.problems(world).into_iter();
                report
                    .errors
                    .extend(problems.map(|p| format!("{ARMS_FILE}: {p}")));
            }
        }
    }
    // How blows land in a fight in real time, where the data says.
    let combat = dir.join(COMBAT_FILE);
    if combat.exists() {
        let read = std::fs::read_to_string(&combat).map_err(|e| e.to_string());
        let problems = match read.and_then(|text| CombatRules::parse(&text)) {
            Err(error) => vec![error],
            Ok(rules) => rules.problems(),
        };
        let named = problems.iter().map(|p| format!("{COMBAT_FILE}: {p}"));
        report.errors.extend(named);
    }
    // The texts to read, where the data has them.
    let texts = dir.join(TEXTS_FILE);
    if texts.exists() {
        let read = std::fs::read_to_string(&texts).map_err(|e| e.to_string());
        if let Err(error) = read.and_then(|text| TextBook::parse(&text)) {
            report.errors.push(format!("{TEXTS_FILE}: {error}"));
        }
    }
    // The NPC generator's data (crates/varif-gen), where there is any: it
    // must read, and name only regions and factions the world has.
    let gen = dir.join(varif_gen::npc::NPC_DATA_FILE);
    if gen.exists() {
        let where_ = varif_gen::npc::NPC_DATA_FILE;
        match std::fs::read_to_string(&gen)
            .map_err(|e| e.to_string())
            .and_then(|text| varif_gen::npc::parse_npc_data(&text))
        {
            Err(error) => report.errors.push(format!("{where_}: {error}")),
            Ok(data) => {
                let problems = data
                    .problems()
                    .into_iter()
                    .chain(data.world_problems(world));
                report
                    .errors
                    .extend(problems.map(|p| format!("{where_}: {p}")));
            }
        }
    }
    // The view's lighting files, where there are any: each must read, and
    // name the region its file is called after.
    report
        .errors
        .extend(lighting_problems(&dir.join(LIGHTING_DIR), |key| {
            world.regions.iter().any(|r| r.key.key() == key)
        }));
    report
        .errors
        .extend(materials_problem(&dir.join(MATERIALS_FILE)));
    report
        .errors
        .extend(constellations_problem(&dir.join(CONSTELLATIONS_FILE)));
}

/// What is wrong with the lighting files in `dir`; nothing when there is no
/// such folder.
fn lighting_problems(dir: &Path, is_region: impl Fn(&str) -> bool) -> Vec<String> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut files: Vec<_> = match std::fs::read_dir(dir) {
        Ok(entries) => entries.flatten().map(|entry| entry.path()).collect(),
        Err(error) => return vec![format!("{LIGHTING_DIR}: {error}")],
    };
    files.retain(|path| path.extension().is_some_and(|e| e == "ron"));
    files.sort();
    let mut problems = Vec::new();
    let mut has_default = false;
    for path in files {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let read = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| parse_lighting(&text).map_err(|e| e.to_string()));
        let problem = match read {
            Err(error) => Some(error),
            Ok(file) if stem == DEFAULT_LIGHTING => file
                .region
                .map(|region| format!("the default is for no one region, but names {region}")),
            Ok(file) if file.region.as_deref() != Some(&*stem) => {
                Some(format!("must say region: Some({stem:?}), as its name does"))
            }
            Ok(_) if !is_region(&stem) => Some("no region has this key".to_string()),
            Ok(_) => None,
        };
        has_default |= stem == DEFAULT_LIGHTING;
        problems.extend(problem.map(|p| format!("{LIGHTING_DIR}/{stem}.ron: {p}")));
    }
    if !has_default {
        problems.push(format!("{LIGHTING_DIR}: no {DEFAULT_LIGHTING}.ron"));
    }
    problems
}

/// What is wrong with the view's materials file at `path`; nothing when there
/// is no such file.
fn materials_problem(path: &Path) -> Option<String> {
    if !path.exists() {
        return None;
    }
    let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
    let error = read
        .and_then(|text| parse_materials(&text).map_err(|e| e.to_string()))
        .err()?;
    Some(format!("{MATERIALS_FILE}: {error}"))
}

/// What is wrong with the greenery file at `path`; nothing when there is no
/// such file. With `table`, it may only name a biome or an overlay there is.
fn greenery_problems(path: &Path, table: Option<&BiomeTable>) -> Vec<String> {
    if !path.exists() {
        return Vec::new();
    }
    let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
    let problems = match read.and_then(|text| parse_greenery(&text).map_err(|e| e.to_string())) {
        Ok(greenery) => table.map_or_else(Vec::new, |table| greenery.biome_problems(table)),
        Err(error) => vec![error],
    };
    let named = |problem| format!("{GREENERY_FILE}: {problem}");
    problems.into_iter().map(named).collect()
}

/// What is wrong with the constellations file at `path`; nothing when there
/// is no such file.
fn constellations_problem(path: &Path) -> Option<String> {
    if !path.exists() {
        return None;
    }
    let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
    let error = read
        .and_then(|text| parse_constellations(&text).map_err(|e| e.to_string()))
        .err()?;
    Some(format!("{CONSTELLATIONS_FILE}: {error}"))
}

/// What is wrong with `render/audio.ron` at `path`; nothing when there is no
/// such file. When `assets_dir` is given, each track's file must be there, and
/// with `table`, music may only go to a situation or a biome there is.
/// With `world`, cue places must exist.
fn audio_problems(
    path: &Path,
    assets_dir: Option<&Path>,
    table: Option<&BiomeTable>,
    world: Option<&varif_core::World>,
) -> Vec<String> {
    if !path.exists() {
        return Vec::new();
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => return vec![format!("{AUDIO_FILE}: {error}")],
    };
    let audio = match parse_audio(&text) {
        Ok(audio) => audio,
        Err(error) => return vec![format!("{AUDIO_FILE}: {error}")],
    };
    let mut problems = Vec::new();
    if let Some(assets_dir) = assets_dir {
        problems.extend(audio_asset_problems(&audio, assets_dir));
    }
    if let Some(table) = table {
        problems.extend(audio_situation_problems(&audio, table));
    }
    if let Some(world) = world {
        let places = world
            .places
            .iter()
            .map(|place| place.key.clone())
            .collect::<BTreeSet<_>>();
        problems.extend(audio_world_problems(&audio, &places));
    }
    problems
        .into_iter()
        .map(|problem| format!("{AUDIO_FILE}: {problem}"))
        .collect()
}

/// What is wrong with `render/models.ron` at `path`; nothing when there is no
/// such file. When `assets_dir` is given, each model's file must be there,
/// and each file there must be listed.
fn models_problems(path: &Path, assets_dir: Option<&Path>) -> Vec<String> {
    if !path.exists() {
        return Vec::new();
    }
    let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
    let problems = match read.and_then(|text| parse_models(&text).map_err(|e| e.to_string())) {
        Ok(models) => assets_dir.map_or(Vec::new(), |assets| models.asset_problems(assets)),
        Err(error) => vec![error],
    };
    let named = |problem| format!("{MODELS_FILE}: {problem}");
    problems.into_iter().map(named).collect()
}

/// What is wrong with `render/terrain_textures.ron` at `path`; nothing when
/// there is no such file.
fn terrain_textures_problems(
    path: &Path,
    table: Option<&BiomeTable>,
    textures_dir: Option<&Path>,
) -> Vec<String> {
    if !path.exists() {
        return Vec::new();
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => return vec![format!("{TERRAIN_TEXTURES_FILE}: {error}")],
    };
    let textures = match parse_terrain_textures(&text) {
        Ok(textures) => textures,
        Err(error) => return vec![format!("{TERRAIN_TEXTURES_FILE}: {error}")],
    };
    let mut problems = Vec::new();
    if let Some(table) = table {
        problems.extend(
            textures
                .biome_problems(table)
                .into_iter()
                .map(|p| format!("{TERRAIN_TEXTURES_FILE}: {p}")),
        );
    }
    if let Some(textures_dir) = textures_dir {
        problems.extend(
            textures
                .asset_problems(textures_dir)
                .into_iter()
                .map(|p| format!("{TERRAIN_TEXTURES_FILE}: {p}")),
        );
    }
    problems
}

/// What is wrong with `render/transitions.ron` in the data folder `dir`;
/// nothing when there is no such file.
fn transitions_problems(dir: &Path, table: Option<&BiomeTable>) -> Vec<String> {
    let path = dir.join(TRANSITIONS_FILE);
    if !path.exists() {
        return Vec::new();
    }
    let read = |path: &Path| std::fs::read_to_string(path).map_err(|e| e.to_string());
    let problems = match read(&path).and_then(|text| parse_transitions(&text)) {
        Ok(transitions) => {
            // What is wrong with the textures file itself is told elsewhere.
            let textures = read(&dir.join(TERRAIN_TEXTURES_FILE)).ok();
            let textures = textures.and_then(|text| parse_terrain_textures(&text).ok());
            match (table, textures) {
                (Some(table), Some(textures)) => transitions.problems(table, &textures),
                _ => Vec::new(),
            }
        }
        Err(error) => vec![error],
    };
    let named = |problem| format!("{TRANSITIONS_FILE}: {problem}");
    problems.into_iter().map(named).collect()
}

/// A warning when the streams were worked out from another height map than
/// the one in `maps_dir` today, or when there are none.
fn streams_warning(maps_dir: &Path, maps: &WorldMaps) -> Option<String> {
    let today = varif_core::survey_base(maps_dir).ok()?;
    let why = match maps.streams.base() {
        Some(base) if base == today => return None,
        Some(_) => "the height map has changed since they were worked out",
        None => "there are none",
    };
    Some(format!(
        "world/maps/{STREAMS_FILE}: streams, rivers and ponds: {why}; run \
         `cargo run --release -- survey-water`"
    ))
}

/// A warning for each edited chunk whose `base` is not the height map in
/// `maps_dir` today: the edit was made against another sculpt, so it may
/// now be applied twice or in the wrong place (spec §10.2).
fn edit_base_warnings(maps_dir: &Path, edits: &TerrainEdits) -> Vec<String> {
    let mut warnings = Vec::new();
    if edits.is_empty() {
        return warnings;
    }
    let Ok(png) = std::fs::read(maps_dir.join(varif_core::maps::HEIGHT_PNG)) else {
        return warnings;
    };
    let today = height_base(&png);
    for (coord, chunk) in edits.chunks() {
        if let Some(base) = &chunk.base {
            if *base != today {
                warnings.push(format!(
                    "world/{EDITS_DIR}/{}.ron: made against another height.png ({base}); today's is {today}",
                    edits_file_stem(coord)
                ));
            }
        }
    }
    warnings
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

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// A broken weather file is an error, and so is a broken height map,
    /// each reported alone.
    #[test]
    fn a_broken_weather_file_or_height_map_is_an_error() {
        let dir = std::env::temp_dir().join(format!("varif-check-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&data(), &dir);
        let weather = dir.join("world/weather.ron");
        let good = std::fs::read(&weather).unwrap();
        std::fs::write(&weather, "(climates: [])").unwrap();
        let broken_weather = check_data(&dir);
        std::fs::write(&weather, good).unwrap();
        std::fs::write(dir.join("world/maps/height.png"), b"not a png").unwrap();
        let broken_map = check_data(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            broken_weather
                .errors
                .iter()
                .any(|e| e.contains("weather.ron: no climates")),
            "{:?}",
            broken_weather.errors
        );
        assert_eq!(broken_map.errors.len(), 1, "{:?}", broken_map.errors);
        assert!(
            broken_map.errors[0].contains("height.png"),
            "{:?}",
            broken_map.errors
        );
    }

    /// A merchant who is nobody, and a good nobody lists, are errors. The
    /// caravans of that town still have its stablehand to ask about them.
    #[test]
    fn a_broken_trade_file_is_an_error() {
        let dir = std::env::temp_dir().join(format!("varif-check-trade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&data(), &dir);
        let file = dir.join(TRADE_FILE);
        let good = std::fs::read_to_string(&file).unwrap();
        let broken = good
            .replacen("person: \"syla\"", "person: \"nobody\"", 1)
            .replacen("cheap: [\"furs\"]", "cheap: [\"fur\"]", 1);
        std::fs::write(&file, broken).unwrap();
        let report = check_data(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let errors = &report.errors;
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].contains("\"fur\""), "{errors:?}");
        assert!(errors[1].contains("\"nobody\""), "{errors:?}");
    }

    /// The overlay map is optional; a colour it uses that is no overlay's is
    /// an error. The biome map stands in for one: its size is right and its
    /// colours are not.
    #[test]
    fn an_overlay_map_with_an_unknown_colour_is_an_error() {
        let dir = std::env::temp_dir().join(format!("varif-check-overlay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&data(), &dir);
        let maps = dir.join("world/maps");
        std::fs::copy(maps.join("biome.png"), maps.join("overlay.png")).unwrap();
        let report = check_data(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
        assert!(
            report.errors[0].contains("overlay.png")
                && report.errors[0].contains("no overlay in the biome table"),
            "{:?}",
            report.errors
        );
    }

    #[test]
    fn a_broken_materials_file_is_an_error() {
        let path = std::env::temp_dir().join(format!("varif-materials-{}.ron", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert_eq!(materials_problem(&path), None);
        let good = std::fs::read_to_string(data().join(MATERIALS_FILE)).unwrap();
        std::fs::write(&path, &good).unwrap();
        assert_eq!(materials_problem(&path), None);
        std::fs::write(
            &path,
            good.replacen("roughness: 0.4,", "roughness: 0.1,", 1),
        )
        .unwrap();
        let found = materials_problem(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            found.as_deref(),
            Some("render/materials.ron: water.roughness must be from 0.35 to 1")
        );
    }

    #[test]
    fn a_broken_greenery_file_is_an_error() {
        let path = std::env::temp_dir().join(format!("varif-greenery-{}.ron", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert!(greenery_problems(&path, None).is_empty());
        let good = std::fs::read_to_string(data().join(GREENERY_FILE)).unwrap();
        let biomes = std::fs::read_to_string(data().join("world/maps/biome_table.ron")).unwrap();
        let table = BiomeTable::from_text(&biomes).unwrap();
        std::fs::write(&path, good.replacen("\"marsh\"", "\"mire\"", 1)).unwrap();
        let found = greenery_problems(&path, Some(&table));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            found,
            ["render/greenery.ron: no overlay is called \"mire\""]
        );
    }

    #[test]
    fn a_broken_constellations_file_is_an_error() {
        let name = format!("varif-constellations-{}.ron", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        assert_eq!(constellations_problem(&path), None);
        let good = std::fs::read_to_string(data().join(CONSTELLATIONS_FILE)).unwrap();
        std::fs::write(&path, &good).unwrap();
        assert_eq!(constellations_problem(&path), None);
        std::fs::write(&path, good.replacen("\"Hare\"", "\"Rabbit\"", 1)).unwrap();
        let found = constellations_problem(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            found.as_deref(),
            Some("render/constellations.ron: no Akstada is called \"Rabbit\"")
        );
    }

    #[test]
    fn a_broken_models_file_is_an_error() {
        let path = std::env::temp_dir().join(format!("varif-models-{}.ron", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        assert!(models_problems(&path, Some(&assets)).is_empty());
        let good = std::fs::read_to_string(data().join(MODELS_FILE)).unwrap();
        std::fs::write(&path, &good).unwrap();
        assert!(models_problems(&path, Some(&assets)).is_empty());
        std::fs::write(
            &path,
            good.replacen("\"item_niaviopti\"", "\"item_missing\"", 1),
        )
        .unwrap();
        let found = models_problems(&path, Some(&assets));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            found,
            [
                "render/models.ron: there is no models/item_missing.glb",
                "render/models.ron: models/item_niaviopti.glb is not listed",
            ]
        );
    }

    #[test]
    fn a_broken_audio_file_is_an_error() {
        let dir = std::env::temp_dir().join(format!("varif-audio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("audio.ron");
        assert!(audio_problems(&path, None, None, None).is_empty());

        let good = std::fs::read_to_string(data().join(AUDIO_FILE)).unwrap();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        std::fs::write(&path, &good).unwrap();
        assert!(audio_problems(&path, Some(&assets), None, None).is_empty());

        std::fs::write(&path, good.replacen("gain: 1.0", "gain: 3.0", 1)).unwrap();
        let found = audio_problems(&path, Some(&assets), None, None);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("main_theme.gain 3 must be from 0 to 2"),
            "{found:?}"
        );

        std::fs::write(
            &path,
            good.replacen("audio/music/main_theme.ogg", "audio/music/missing.ogg", 1),
        )
        .unwrap();
        let found = audio_problems(&path, Some(&assets), None, None);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("missing.ogg"), "{found:?}");
    }

    #[test]
    fn a_broken_terrain_textures_file_is_an_error() {
        let dir = std::env::temp_dir().join(format!("varif-terrain-tex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("terrain_textures.ron");
        assert!(terrain_textures_problems(&path, None, None).is_empty());

        let good = std::fs::read_to_string(data().join(TERRAIN_TEXTURES_FILE)).unwrap();
        let table = BiomeTable::from_text(
            &std::fs::read_to_string(data().join("world/maps/biome_table.ron")).unwrap(),
        )
        .unwrap();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures");

        std::fs::write(&path, &good).unwrap();
        assert!(terrain_textures_problems(&path, Some(&table), Some(&assets)).is_empty());

        // Unknown biome key
        std::fs::write(&path, good.replacen("\"shentzlia\":", "\"nowhere\":", 1)).unwrap();
        let found = terrain_textures_problems(&path, Some(&table), Some(&assets));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("no biome is called \"nowhere\""),
            "{found:?}"
        );

        // Non-positive tile_size_m
        std::fs::write(
            &path,
            good.replacen(
                "\"withered_grass\": (tile_size_m: 8.0)",
                "\"withered_grass\": (tile_size_m: 0.0)",
                1,
            ),
        )
        .unwrap();
        let found = terrain_textures_problems(&path, Some(&table), Some(&assets));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("tile_size_m"), "{found:?}");

        // Missing texture folder on disk
        let empty_assets = dir.join("empty_assets");
        std::fs::create_dir_all(&empty_assets).unwrap();
        std::fs::write(&path, &good).unwrap();
        let found = terrain_textures_problems(&path, Some(&table), Some(&empty_assets));
        assert_eq!(found.len(), 37, "{found:?}");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Each lighting file must read, a region's must carry the name of a
    /// region, and the default must be there; no folder at all is fine.
    #[test]
    fn broken_lighting_files_are_errors() {
        let dir = std::env::temp_dir().join(format!("varif-check-light-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let problems = || lighting_problems(&dir, |key| key == "shentz");
        assert!(problems().is_empty());
        copy_dir(&data().join(LIGHTING_DIR), &dir);
        assert!(problems().is_empty(), "{:?}", problems());
        let good = std::fs::read_to_string(dir.join("default.ron")).unwrap();
        let named = |region: &str| {
            good.replacen(
                "format: 2,",
                &format!("format: 2, region: Some({region:?}),"),
                1,
            )
        };
        std::fs::write(dir.join("shentz.ron"), named("shentz")).unwrap();
        assert!(problems().is_empty(), "{:?}", problems());
        // Another region's name, a region there isn't, and a bad colour.
        std::fs::write(dir.join("shentz.ron"), named("aphlora")).unwrap();
        std::fs::write(dir.join("nowhere.ron"), named("nowhere")).unwrap();
        std::fs::write(
            dir.join("default.ron"),
            good.replacen("#BE8B54", "#BE8B5", 1),
        )
        .unwrap();
        let found = problems();
        std::fs::remove_file(dir.join("default.ron")).unwrap();
        let without_default = problems();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(
            found[0].contains("default.ron: night.sun_color"),
            "{found:?}"
        );
        assert!(found[1].contains("nowhere.ron: no region"), "{found:?}");
        assert!(found[2].contains("shentz.ron: must say"), "{found:?}");
        assert!(
            without_default
                .iter()
                .any(|p| p.ends_with("no default.ron")),
            "{without_default:?}"
        );
    }

    /// Strict mode fails on warnings and plain mode does not; an error
    /// always fails.
    #[test]
    fn the_exit_code_follows_errors_and_strictness() {
        let report = |errors: &[&str], warnings: &[&str]| Report {
            errors: errors.iter().map(|e| e.to_string()).collect(),
            warnings: warnings.iter().map(|w| w.to_string()).collect(),
            notes: vec!["a note".to_string()],
        };
        for (name, report, strict, code) in [
            ("a warning, plain", report(&[], &["a warning"]), false, 0),
            ("a warning, strict", report(&[], &["a warning"]), true, 1),
            ("an error, plain", report(&["an error"], &[]), false, 1),
        ] {
            assert_eq!(report.exit_code(strict), code, "{name}");
        }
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
    fn the_report_lists_errors_warnings_and_notes_then_a_summary() {
        let report = Report {
            errors: vec!["broken".to_string()],
            warnings: vec!["odd".to_string()],
            notes: vec!["meant?".to_string()],
        };
        assert_eq!(
            report.text(),
            "error: broken\nwarning: odd\nnote: meant?\n1 error, 1 warning.\n"
        );
    }
}
