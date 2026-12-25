//! Making a batch (design, 4.2 and 4.3).
//!
//! **Same seed, same batch.** `Rng::new(seed)` is the master stream, and NPC
//! *i* draws from its own `Rng::new(master.next_u64())`, so an NPC never
//! depends on how many draws an earlier one used, only on the names and
//! roles they took: a batch of 5 is the first 5 of a batch of 20.
//!
//! **Fixed draw order, every draw always made.** Sex, standing, age, blood,
//! Akstada, attitude, marital, role, Line, suffix chance, suffix pick, name,
//! greeting, one draw per topic, site, then farewell. Pinning a trait with a
//! parameter overrides its draw but does not shift the next one.
//!
//! **No repeated names** inside a batch, nor any reserved or held-back name,
//! until a pool runs out; then the batch says so. A name or key in the
//! [`Registry`] is never given out again: when a pool has nothing else, that
//! NPC is left out.

use super::data::{
    Gate, LineDef, LineKind, LineTemplate, Marital, NameDef, NpcData, RegionDef, RoleDef, Standing,
    Status,
};
use super::params::{OnExhaust, Params, MAX_COUNT};
use super::registry::Registry;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use varif_core::rng::{roll_chance, roll_range, Rng};
use varif_core::{
    Akstada, Blood, Character, DialogueLine, FactionId, NewCharacter, PersonFile, Role, Sex,
    SiteKind, Tongue,
};

/// Why a batch could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenError {
    UnknownRegion(String),
    UnknownRole(String),
    BadCount(u32),
    BadAge(u32, u32),
    BadAttitude(u32, u32),
    BadChance(u32),
    BadKeyPrefix(String),
    BlankPlace,
    /// Line members were asked for in a region with no Line.
    NoLines(String),
    /// A pool has no names at all, so not even a duplicate can be drawn.
    EmptyPool(String),
    /// The sheet the generator built was refused. A bug, or bad data.
    Sheet(String),
}

impl fmt::Display for GenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GenError::UnknownRegion(key) => write!(f, "the data file has no region {key}"),
            GenError::UnknownRole(key) => write!(f, "the data file has no role {key}"),
            GenError::BadCount(n) => write!(f, "count {n} is outside 1 to {MAX_COUNT}"),
            GenError::BadAge(a, b) => write!(f, "ages {a} to {b} run backwards"),
            GenError::BadAttitude(a, b) => {
                write!(f, "attitudes {a} to {b} must run upward within 0 to 100")
            }
            GenError::BadChance(n) => write!(f, "line chance {n} is over 100"),
            GenError::BadKeyPrefix(p) => write!(
                f,
                "key prefix {p:?} may use only lower-case letters, digits, _ and -"
            ),
            GenError::BlankPlace => write!(f, "a batch needs a place"),
            GenError::NoLines(region) => write!(f, "region {region} has no Lines to draw from"),
            GenError::EmptyPool(pool) => write!(f, "no given name fits {pool}"),
            GenError::Sheet(error) => write!(f, "a generated sheet was refused: {error}"),
        }
    }
}

impl std::error::Error for GenError {}

/// What the generator decided about one NPC that the person file does not
/// hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcMeta {
    /// Their place in the batch, from 0.
    pub index: u32,
    /// The seed of their own stream.
    pub seed: u64,
    pub standing: Standing,
    /// Set for Line members only.
    pub marital: Option<Marital>,
    pub given: String,
    /// The Line's faction key, for a Line member.
    pub line: Option<String>,
    pub suffix: Option<String>,
    /// How they are addressed: Nivaer, Hylvisi, Vaer.
    pub address: String,
    /// The role key, for a commoner.
    pub role: Option<String>,
    /// A commoner's trade by-name: "the miller". Not part of their name.
    pub byname: Option<String>,
    /// True when their name repeats one in use, because the pool ran out.
    pub name_duplicate: bool,
    /// Every status of what went into them.
    pub statuses: BTreeSet<Status>,
}

/// One generated person and how they were made.
#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    pub person: PersonFile,
    pub meta: NpcMeta,
}

/// How the batch went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub requested: u32,
    pub generated: u32,
    /// The pools that ran out, by description, in the order they did.
    pub exhausted_pools: Vec<String>,
    pub duplicates: u32,
    /// NPCs left out because every name that fits them is in the registry.
    pub left_out: u32,
    /// Commoners left out because no role they could be given has a site
    /// at the place.
    pub no_role: u32,
    pub stopped_early: bool,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub params: Params,
    pub npcs: Vec<Npc>,
    pub report: Report,
}

/// Makes a batch. The same data, parameters and registry always give the
/// same batch.
pub fn generate(data: &NpcData, params: &Params, registry: &Registry) -> Result<Batch, GenError> {
    let region = check(data, params)?;
    let lines: Vec<&LineDef> = region.lines.iter().filter_map(|l| data.line(l)).collect();
    let pinned_role = match &params.role {
        Some(key) => Some(
            data.role(key)
                .ok_or_else(|| GenError::UnknownRole(key.clone()))?,
        ),
        None => None,
    };
    let language = params.language.unwrap_or(region.tongue);
    let mut tongues = vec![language];
    for tongue in &params.also {
        if !tongues.contains(tongue) {
            tongues.push(*tongue);
        }
    }

    let mut report = Report {
        requested: params.count,
        ..Report::default()
    };
    if language != region.tongue && params.language.is_some() {
        report.warnings.push(format!(
            "{} is not the tongue of {}; names still come from {}",
            language.name(),
            region.key,
            region.heritage.name()
        ));
    }

    let maker = Maker {
        data,
        params,
        registry,
        region,
        lines,
        pinned_role,
        tongues: &tongues,
    };
    let mut used = Used::default();
    let mut master = Rng::new(params.seed);
    let mut npcs = Vec::new();
    for index in 0..params.count {
        let seed = master.next_u64();
        let draws = maker.roll(seed);
        match maker.make(index, seed, draws, &mut used, &mut report)? {
            Made::Npc(npc) => npcs.push(*npc),
            Made::LeftOut => continue,
            Made::Stop => break,
        }
    }
    report.generated = npcs.len() as u32;
    Ok(Batch {
        params: params.clone(),
        npcs,
        report,
    })
}

/// What one batch is made from: the data, the parameters, the registry,
/// and what was worked out from them before the first NPC.
struct Maker<'a> {
    data: &'a NpcData,
    params: &'a Params,
    registry: &'a Registry,
    region: &'a RegionDef,
    lines: Vec<&'a LineDef>,
    pinned_role: Option<&'a RoleDef>,
    tongues: &'a [Tongue],
}

/// The names and keys given out so far in the batch.
#[derive(Default)]
struct Used<'a> {
    names: BTreeSet<String>,
    keys: BTreeSet<String>,
    /// How many commoners took each role, by role key.
    roles: BTreeMap<&'a str, u32>,
}

/// What came of one NPC's turn.
enum Made {
    Npc(Box<Npc>),
    /// Their name pool had nothing left to give, so they are left out.
    LeftOut,
    /// A pool ran out with [`OnExhaust::Stop`]: the batch ends here.
    Stop,
}

/// One NPC's draws, every one made in the fixed order (see the module
/// docs), with the traits a parameter pins already put in.
struct Draws<'a> {
    sex: Sex,
    standing: Standing,
    age: u32,
    blood: Blood,
    akstada: Akstada,
    attitude: u32,
    marital: Marital,
    role_draw: u64,
    line: Option<&'a LineDef>,
    suffix_roll: bool,
    suffix_draw: u64,
    name_draw: u64,
    greeting_draw: u64,
    topic_draws: Vec<u64>,
    site_draw: u64,
    farewell_draw: u64,
}

impl<'a> Maker<'a> {
    /// Makes every draw for the NPC whose stream starts at `seed`.
    fn roll(&self, seed: u64) -> Draws<'a> {
        let (data, params) = (self.data, self.params);
        let mut rng = Rng::new(seed);
        let mut d = || rng.next_u64();

        let sex = pick_or(params.sex, d(), &Sex::ALL);
        let line_roll = roll_chance(d(), params.line_chance);
        let standing = match params.standing {
            Some(standing) => standing,
            None if line_roll && !self.lines.is_empty() => Standing::Line,
            None => Standing::Commoner,
        };
        let age = roll_range(d(), params.age.0, params.age.1);
        let blood = pick_or(params.blood, d(), &Blood::ALL);
        let akstada = pick_or(params.akstada, d(), &Akstada::ALL);
        let attitude = roll_range(d(), params.attitude.0, params.attitude.1);
        let marital = pick_or(params.marital, d(), &Marital::ALL);
        let role_draw = d();
        let line_draw = d();
        let line = match standing {
            Standing::Line => Some(self.lines[index_of(line_draw, self.lines.len())]),
            Standing::Commoner => None,
        };
        let suffix_roll = roll_chance(d(), data.suffix_chance);
        let suffix_draw = d();
        let name_draw = d();
        let greeting_draw = d();
        let topic_draws: Vec<u64> = (0..params.topics).map(|_| d()).collect();
        let site_draw = d();
        let farewell_draw = d();
        Draws {
            sex,
            standing,
            age,
            blood,
            akstada,
            attitude,
            marital,
            role_draw,
            line,
            suffix_roll,
            suffix_draw,
            name_draw,
            greeting_draw,
            topic_draws,
            site_draw,
            farewell_draw,
        }
    }

    /// Makes NPC `index` from its draws.
    fn make(
        &self,
        index: u32,
        seed: u64,
        draws: Draws<'a>,
        used: &mut Used<'a>,
        report: &mut Report,
    ) -> Result<Made, GenError> {
        let (data, params, region) = (self.data, self.params, self.region);
        let Draws {
            sex,
            standing,
            age,
            blood,
            akstada,
            attitude,
            marital,
            role_draw,
            line,
            suffix_roll,
            suffix_draw,
            name_draw,
            greeting_draw,
            topic_draws,
            site_draw,
            farewell_draw,
        } = draws;
        let Some(role) = self.pick_role(role_draw, &used.roles, line.is_none()) else {
            report.no_role += 1;
            return Ok(Made::LeftOut);
        };

        let mut statuses = BTreeSet::from([region.status]);

        // The suffix: old Line members only.
        let suffix = match line {
            Some(_) if suffix_roll => {
                let fits: Vec<_> = data.suffixes.iter().filter(|s| age >= s.min_age).collect();
                (!fits.is_empty()).then(|| fits[index_of(suffix_draw, fits.len())].text.clone())
            }
            _ => None,
        };

        // The name.
        let full = |given: &str| match line {
            Some(line) => format!("{given} {}", line.name),
            None => given.to_string(),
        };
        let (given, duplicate) =
            match self.pick_name(sex, standing, line, name_draw, &used.names, report)? {
                NamePick::Given(given, duplicate) => (given, duplicate),
                NamePick::LeftOut => return Ok(Made::LeftOut),
                NamePick::Stop => return Ok(Made::Stop),
            };
        statuses.insert(given.status);
        used.names.insert(full(&given.name));
        if duplicate {
            report.duplicates += 1;
        }
        let mut name = full(&given.name);
        if let Some(suffix) = &suffix {
            name = format!("{name} {suffix}");
        }

        // Address, title, background and faction.
        let address = match (line, marital) {
            (Some(_), Marital::Unmarried) => data.address.unmarried.of(sex),
            (Some(_), Marital::Married) => data.address.married.of(sex),
            (None, _) => data.address.commoner.of(sex),
        }
        .to_string();
        let (title, background, faction) = match line {
            Some(line) => {
                statuses.insert(line.extant);
                (
                    address.clone(),
                    format!("{address} of the Line of {}", line.name),
                    line.faction.clone(),
                )
            }
            None => {
                *used.roles.entry(role.key.as_str()).or_default() += 1;
                statuses.insert(role.status);
                (
                    role.title.clone(),
                    role.background.clone(),
                    role.faction.clone(),
                )
            }
        };
        let faction = params.faction.clone().unwrap_or(faction);

        let key = unique_key(
            &format!("{}-{}-{}", params.key_prefix, region.key, slug(&name)),
            &used.keys,
            self.registry,
        );
        used.keys.insert(key.clone());

        let meta = NpcMeta {
            index,
            seed,
            standing,
            marital: line.map(|_| marital),
            given: given.name.clone(),
            line: line.map(|l| l.faction.clone()),
            suffix,
            address: address.clone(),
            role: line.is_none().then(|| role.key.clone()),
            byname: line.is_none().then(|| role.byname.clone()).flatten(),
            name_duplicate: duplicate,
            statuses: BTreeSet::new(),
        };

        // Dialogue.
        let who = Who {
            region,
            place: &params.place,
            tongues: self.tongues,
            standing,
            sex,
            age,
            role: line.is_none().then_some(role),
        };
        let fill = |text: &str| {
            text.replace("{given}", &given.name)
                .replace("{name}", &name)
                .replace("{address}", &address)
                .replace("{line}", line.map(|l| l.name.as_str()).unwrap_or(""))
                .replace("{title}", &title)
        };
        let line_draws = LineDraws {
            greeting: greeting_draw,
            topics: topic_draws,
            farewell: farewell_draw,
        };
        let dialogue = self.dialogue(&who, &fill, line_draws, &mut statuses);
        let site = self.site(line, role, site_draw);

        let sheet = Character::new(NewCharacter {
            role: Role::Npc {
                follower: false,
                attitude,
            },
            age,
            sex: Some(sex),
            blood,
            heritage: region.heritage,
            akstada,
            tongues: self.tongues.to_vec(),
            background,
            primary: FactionId::new(faction),
            secondary: Vec::new(),
        })
        .map_err(|e| GenError::Sheet(e.to_string()))?;

        let person = PersonFile {
            key,
            name,
            title,
            at: params.place.clone(),
            site,
            sheet: Some(sheet),
            dialogue,
            ..PersonFile::default()
        };
        Ok(Made::Npc(Box::new(Npc {
            person,
            meta: NpcMeta { statuses, ..meta },
        })))
    }

    /// The role asked for, else one drawn from those the place has a site
    /// for, leaving out the ones kept for asking. A role comes round again
    /// only once every other has been given out, so a town gets one innkeeper
    /// before it gets two. A commoner gets none when no such role has a site
    /// there. A Line member's role is never shown, so theirs may be any.
    fn pick_role(
        &self,
        role_draw: u64,
        given_out: &BTreeMap<&str, u32>,
        commoner: bool,
    ) -> Option<&'a RoleDef> {
        if let Some(role) = self.pinned_role {
            return Some(role);
        }
        let roles = &self.data.roles;
        let drawn: Vec<_> = roles.iter().filter(|r| !r.only_if_asked).collect();
        let suits: Vec<_> = drawn
            .iter()
            .copied()
            .filter(|r| self.params.sites.is_empty() || self.role_sites(r).next().is_some())
            .collect();
        if suits.is_empty() && commoner {
            return None;
        }
        let open = [suits, drawn, roles.iter().collect()]
            .into_iter()
            .find(|open| !open.is_empty())
            .expect("the check refuses a data file without roles");
        let times = |r: &RoleDef| given_out.get(r.key.as_str()).copied().unwrap_or(0);
        let fewest = open.iter().map(|r| times(r)).min().unwrap_or(0);
        let fresh: Vec<_> = open.into_iter().filter(|r| times(r) == fewest).collect();
        Some(fresh[index_of(role_draw, fresh.len())])
    }

    /// The place's sites that suit a role: those it names by key, else those
    /// of its kinds. Every site suits a role that names neither.
    fn role_sites<'s>(
        &'s self,
        role: &'s RoleDef,
    ) -> impl Iterator<Item = &'s (String, SiteKind)> + 's {
        let sites = &self.params.sites;
        let by_key = sites.iter().any(|(key, _)| role.site_keys.contains(key));
        let any = role.site_keys.is_empty() && role.sites.is_empty();
        sites.iter().filter(move |(key, kind)| {
            any || if by_key {
                role.site_keys.contains(key)
            } else {
                role.sites.contains(kind)
            }
        })
    }

    /// Picks a given name from the region's pool for this sex, standing and
    /// Line: a fresh one if any is left, else, when the batch goes on past a
    /// spent pool, one already used in the batch (but never one in the
    /// registry). A spent pool goes in `report`.
    fn pick_name(
        &self,
        sex: Sex,
        standing: Standing,
        line: Option<&LineDef>,
        name_draw: u64,
        used_names: &BTreeSet<String>,
        report: &mut Report,
    ) -> Result<NamePick<'a>, GenError> {
        let (data, region, registry) = (self.data, self.region, self.registry);
        let full = |given: &str| match line {
            Some(line) => format!("{given} {}", line.name),
            None => given.to_string(),
        };
        let pool: Vec<&'a NameDef> = data
            .names
            .iter()
            .filter(|n| {
                n.heritage == region.heritage
                    && n.sex.fits(sex)
                    && n.standing.is_none_or(|s| s == standing)
                    && !data.held_back.contains(&n.name)
            })
            .collect();
        let pool_name = format!(
            "{} {} {}{}",
            region.heritage.name(),
            sex.name(),
            standing.name(),
            line.map(|l| format!(" of {}", l.name)).unwrap_or_default()
        );
        if pool.is_empty() {
            return Err(GenError::EmptyPool(pool_name));
        }
        // Someone in the registry has the name, with or without a suffix.
        let registered = |name: &str| {
            registry.has_name(name)
                || data
                    .suffixes
                    .iter()
                    .any(|s| registry.has_name(&format!("{name} {}", s.text)))
        };
        let open: Vec<_> = pool
            .into_iter()
            .filter(|n| !registered(&full(&n.name)))
            .collect();
        let fresh: Vec<_> = open
            .iter()
            .copied()
            .filter(|n| {
                let name = full(&n.name);
                !used_names.contains(&name) && !data.reserved.contains(&name)
            })
            .collect();
        if !fresh.is_empty() {
            return Ok(NamePick::Given(
                fresh[index_of(name_draw, fresh.len())],
                false,
            ));
        }
        if !report.exhausted_pools.contains(&pool_name) {
            report.exhausted_pools.push(pool_name);
        }
        if self.params.on_exhaust == OnExhaust::Stop {
            report.stopped_early = true;
            return Ok(NamePick::Stop);
        }
        if open.is_empty() {
            report.left_out += 1;
            return Ok(NamePick::LeftOut);
        }
        Ok(NamePick::Given(open[index_of(name_draw, open.len())], true))
    }

    /// A greeting, up to one topic per draw and a farewell, from the lines
    /// that suit `who`, filled in. Each line's status goes in `statuses`.
    fn dialogue(
        &self,
        who: &Who,
        fill: &impl Fn(&str) -> String,
        draws: LineDraws,
        statuses: &mut BTreeSet<Status>,
    ) -> Vec<DialogueLine> {
        let mut dialogue = Vec::new();
        let mut give = |line: &LineTemplate| {
            statuses.insert(line.status);
            dialogue.push(DialogueLine {
                bucket: line.bucket,
                text: fill(&line.text),
                reply: fill(&line.reply),
            });
        };
        let greetings = suited(&self.data.dialogue, LineKind::Greeting, who);
        if !greetings.is_empty() {
            give(greetings[index_of(draws.greeting, greetings.len())]);
        }
        // The first topic is one of their trade's, or of the Lines' for a Line
        // member, if there is any. Nobody has two answers to one question.
        let mut topics = suited(&self.data.dialogue, LineKind::Topic, who);
        for (nth, draw) in draws.topics.into_iter().enumerate() {
            let own: Vec<_> = topics
                .iter()
                .copied()
                .filter(|l| !l.when.role.is_empty() || l.when.standing == Some(Standing::Line))
                .collect();
            let from = if nth == 0 && !own.is_empty() {
                &own
            } else {
                &topics
            };
            if from.is_empty() {
                break;
            }
            let line = from[index_of(draw, from.len())];
            give(line);
            topics.retain(|l| l.text != line.text);
        }
        let farewells = suited(&self.data.dialogue, LineKind::Farewell, who);
        if !farewells.is_empty() {
            give(farewells[index_of(draws.farewell, farewells.len())]);
        }
        dialogue
    }

    /// The site: the one asked for, else one of the place's that suits
    /// their role, else any of the place's.
    fn site(&self, line: Option<&LineDef>, role: &RoleDef, site_draw: u64) -> Option<String> {
        let params = self.params;
        params.site.clone().or_else(|| {
            let suits: Vec<_> = match line {
                Some(_) => params
                    .sites
                    .iter()
                    .filter(|(_, kind)| self.data.line_sites.contains(kind))
                    .collect(),
                None => self.role_sites(role).collect(),
            };
            let from: Vec<_> = if suits.is_empty() {
                params.sites.iter().collect()
            } else {
                suits
            };
            (!from.is_empty()).then(|| from[index_of(site_draw, from.len())].0.clone())
        })
    }
}

/// The draws that pick someone's dialogue lines.
struct LineDraws {
    greeting: u64,
    topics: Vec<u64>,
    farewell: u64,
}

/// What [`Maker::pick_name`] came to.
enum NamePick<'a> {
    /// The name, and whether the batch already gave it out.
    Given(&'a NameDef, bool),
    LeftOut,
    Stop,
}

fn check<'a>(data: &'a NpcData, params: &Params) -> Result<&'a RegionDef, GenError> {
    let region = data
        .region(&params.region)
        .ok_or_else(|| GenError::UnknownRegion(params.region.clone()))?;
    if params.count == 0 || params.count > MAX_COUNT {
        return Err(GenError::BadCount(params.count));
    }
    if params.age.0 > params.age.1 {
        return Err(GenError::BadAge(params.age.0, params.age.1));
    }
    if params.attitude.0 > params.attitude.1 || params.attitude.1 > 100 {
        return Err(GenError::BadAttitude(params.attitude.0, params.attitude.1));
    }
    if params.line_chance > 100 {
        return Err(GenError::BadChance(params.line_chance));
    }
    if params.key_prefix.is_empty()
        || !params
            .key_prefix
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(GenError::BadKeyPrefix(params.key_prefix.clone()));
    }
    if params.place.trim().is_empty() {
        return Err(GenError::BlankPlace);
    }
    if data.roles.is_empty() {
        return Err(GenError::UnknownRole("(none in the data file)".to_string()));
    }
    let has_lines = region.lines.iter().any(|l| data.line(l).is_some());
    if params.standing == Some(Standing::Line) && !has_lines {
        return Err(GenError::NoLines(region.key.clone()));
    }
    Ok(region)
}

/// The pinned value, or the one the draw picks.
fn pick_or<T: Copy>(pinned: Option<T>, draw: u64, all: &[T]) -> T {
    pinned.unwrap_or(all[index_of(draw, all.len())])
}

/// `draw % len`, the form `Rng::chance` uses (design 4.2).
fn index_of(draw: u64, len: usize) -> usize {
    (draw % len as u64) as usize
}

/// A key from a name: lower case, letters and digits kept, anything else a
/// single `-`.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

fn unique_key(base: &str, used: &BTreeSet<String>, registry: &Registry) -> String {
    let free = |key: &String| !used.contains(key) && !registry.has_key(key);
    let first = base.to_string();
    if free(&first) {
        return first;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(free)
        .expect("some number is free")
}

/// What a gate looks at.
struct Who<'a> {
    region: &'a RegionDef,
    place: &'a str,
    tongues: &'a [Tongue],
    standing: Standing,
    sex: Sex,
    age: u32,
    role: Option<&'a RoleDef>,
}

fn suited<'a>(lines: &'a [LineTemplate], kind: LineKind, who: &Who) -> Vec<&'a LineTemplate> {
    lines
        .iter()
        .filter(|l| l.kind == kind && fits(&l.when, who))
        .collect()
}

fn fits(gate: &Gate, who: &Who) -> bool {
    let any = |list: &[Tongue], f: &dyn Fn(&Tongue) -> bool| list.is_empty() || list.iter().any(f);
    any(&gate.language, &|t| who.tongues.first() == Some(t))
        && any(&gate.speaks, &|t| who.tongues.contains(t))
        && (gate.heritage.is_empty() || gate.heritage.contains(&who.region.heritage))
        && (gate.region.is_empty() || gate.region.contains(&who.region.key))
        && (gate.place.is_empty() || gate.place.iter().any(|p| p == who.place))
        && gate.standing.is_none_or(|s| s == who.standing)
        && gate.sex.is_none_or(|s| s == who.sex)
        && (gate.role.is_empty() || who.role.is_some_and(|r| gate.role.contains(&r.key)))
        && gate.age_min.is_none_or(|a| who.age >= a)
        && gate.age_max.is_none_or(|a| who.age <= a)
}
