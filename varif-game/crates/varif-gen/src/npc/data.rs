//! The generator's data file, `data/gen/npcs.ron`: what people are made
//! from. Every entry carries a [`Status`], so filler is easy to find.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use varif_core::{Bucket, FactionId, Heritage, Sex, SiteKind, Tongue, World};

/// Where the generator's data file sits, from the data folder.
pub const NPC_DATA_FILE: &str = "gen/npcs.ron";

/// How sure an entry is (design, front matter).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Status {
    /// Read in the lore vault, the Dictionary or the repo.
    Source,
    /// Casimir said so.
    Decided,
    /// A choice no source backs.
    Assumption,
    /// Needs a canon check before anyone builds on it.
    Verify,
    /// A rule suggested, not yet agreed.
    Proposed,
    /// Invented filler, to be replaced.
    Placeholder,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Source => "Source",
            Status::Decided => "Decided",
            Status::Assumption => "Assumption",
            Status::Verify => "Verify",
            Status::Proposed => "Proposed",
            Status::Placeholder => "Placeholder",
        }
    }
}

/// Which sex a given name serves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NameSex {
    /// The source gives no sex, so the name serves either.
    #[default]
    Any,
    Female,
    Male,
}

impl NameSex {
    pub fn fits(self, sex: Sex) -> bool {
        match self {
            NameSex::Any => true,
            NameSex::Female => sex == Sex::Female,
            NameSex::Male => sex == Sex::Male,
        }
    }
}

/// Whether someone belongs to a Line or is a commoner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Standing {
    Line,
    Commoner,
}

impl Standing {
    pub fn name(self) -> &'static str {
        match self {
            Standing::Line => "line",
            Standing::Commoner => "commoner",
        }
    }
}

/// Whether a Line member is married, which picks Nivaer or Hylvaer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Marital {
    Unmarried,
    Married,
}

impl Marital {
    pub const ALL: [Marital; 2] = [Marital::Unmarried, Marital::Married];

    pub fn name(self) -> &'static str {
        match self {
            Marital::Unmarried => "unmarried",
            Marital::Married => "married",
        }
    }
}

/// The whole data file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NpcData {
    pub regions: Vec<RegionDef>,
    pub lines: Vec<LineDef>,
    pub names: Vec<NameDef>,
    /// Given names kept for hand-made characters, never drawn (NPC-02).
    #[serde(default)]
    pub held_back: Vec<String>,
    /// Full names never generated: canon people.
    #[serde(default)]
    pub reserved: Vec<String>,
    pub roles: Vec<RoleDef>,
    /// The kinds of site a Line member is placed at, best first, when the
    /// batch's place has sites and the command names none.
    #[serde(default)]
    pub line_sites: Vec<SiteKind>,
    pub address: Address,
    #[serde(default)]
    pub suffixes: Vec<SuffixDef>,
    /// The chance out of 100 that an old enough Line member takes a suffix.
    #[serde(default)]
    pub suffix_chance: u32,
    #[serde(default)]
    pub dialogue: Vec<LineTemplate>,
}

/// What a region means to the generator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionDef {
    /// A region key in `regions.ron`.
    pub key: String,
    pub heritage: Heritage,
    /// The tongue a person from here speaks first, unless told otherwise.
    pub tongue: Tongue,
    /// The faction keys of the Lines a Line member here can belong to.
    #[serde(default)]
    pub lines: Vec<String>,
    pub status: Status,
    #[serde(default)]
    pub source: String,
}

/// A Line a generated person can belong to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LineDef {
    /// Its faction key in `factions.ron`, such as `line-dane`.
    pub faction: String,
    /// The name its members carry: Dane.
    pub name: String,
    /// Whether it stands in 192 zdy (NPC-01).
    pub extant: Status,
}

/// One given name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NameDef {
    pub name: String,
    pub heritage: Heritage,
    #[serde(default)]
    pub sex: NameSex,
    /// Kept to Line members or to commoners; `None` serves both.
    #[serde(default)]
    pub standing: Option<Standing>,
    pub status: Status,
    #[serde(default)]
    pub source: String,
}

/// What a commoner does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoleDef {
    pub key: String,
    pub title: String,
    pub background: String,
    /// Their primary faction's key.
    pub faction: String,
    /// A trade by-name: "the miller".
    #[serde(default)]
    pub byname: Option<String>,
    /// The kinds of site they are placed at, when the batch's place has
    /// sites and the command names none. Empty: any site.
    #[serde(default)]
    pub sites: Vec<SiteKind>,
    /// Sites by key, tried before `sites`: a farmer goes to "farms" where a
    /// place has one. A role that names sites, by key or kind, is drawn only
    /// where the place has one of them.
    #[serde(default)]
    pub site_keys: Vec<String>,
    /// Never drawn, only made when the command names the role: for work that
    /// needs something set up by hand, such as a guard.
    #[serde(default)]
    pub only_if_asked: bool,
    pub status: Status,
}

/// A female and a male form of one address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forms {
    pub female: String,
    pub male: String,
}

impl Forms {
    pub fn of(&self, sex: Sex) -> &str {
        match sex {
            Sex::Female => &self.female,
            Sex::Male => &self.male,
        }
    }
}

/// How people are addressed (Dictionary).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    /// An unmarried Line member: Nivisi, Nivaer.
    pub unmarried: Forms,
    /// A married or ruling Line member: Hylvisi, Hylvaer.
    pub married: Forms,
    /// One with no Line title: Visi, Vaer.
    pub commoner: Forms,
}

/// A suffix an old Line member's name can take.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuffixDef {
    pub text: String,
    pub min_age: u32,
}

/// Whether a dialogue line opens a conversation, is a topic in it or ends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    Greeting,
    Topic,
    /// What they say as the player leaves, in `reply`. Its bucket is
    /// [`Bucket::Farewell`].
    Farewell,
}

/// A dialogue line a generated NPC can be given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LineTemplate {
    pub kind: LineKind,
    /// The bucket that must be open for the game to offer it.
    pub bucket: Bucket,
    #[serde(default)]
    pub when: Gate,
    pub text: String,
    #[serde(default)]
    pub reply: String,
    pub status: Status,
    #[serde(default)]
    pub source: String,
}

/// Which NPCs a dialogue line suits. Every field given must match, and any
/// value inside a list may. An empty gate suits everyone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Gate {
    /// Their first tongue.
    #[serde(default)]
    pub language: Vec<Tongue>,
    /// Any tongue they speak.
    #[serde(default)]
    pub speaks: Vec<Tongue>,
    #[serde(default)]
    pub heritage: Vec<Heritage>,
    #[serde(default)]
    pub region: Vec<String>,
    /// The key of the place they live at.
    #[serde(default)]
    pub place: Vec<String>,
    #[serde(default)]
    pub standing: Option<Standing>,
    #[serde(default)]
    pub sex: Option<Sex>,
    #[serde(default)]
    pub role: Vec<String>,
    #[serde(default)]
    pub age_min: Option<u32>,
    #[serde(default)]
    pub age_max: Option<u32>,
}

/// Reads the data file's text.
pub fn parse_npc_data(text: &str) -> Result<NpcData, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

/// A problem in the data file, found without the world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataProblem(pub String);

impl fmt::Display for DataProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl NpcData {
    pub fn region(&self, key: &str) -> Option<&RegionDef> {
        self.regions.iter().find(|r| r.key == key)
    }

    pub fn line(&self, faction: &str) -> Option<&LineDef> {
        self.lines.iter().find(|l| l.faction == faction)
    }

    pub fn role(&self, key: &str) -> Option<&RoleDef> {
        self.roles.iter().find(|r| r.key == key)
    }

    /// Everything wrong inside the file on its own: repeated keys, a region
    /// naming a Line the file lacks, a heritage with no names, a farewell
    /// nobody would say or none that suits everyone, a suffix chance over
    /// 100. The world's keys are checked by [`NpcData::world_problems`].
    pub fn problems(&self) -> Vec<DataProblem> {
        let mut problems = Vec::new();
        let mut say = |text: String| problems.push(DataProblem(text));
        repeats(
            self.regions.iter().map(|r| r.key.as_str()),
            "region",
            &mut say,
        );
        repeats(
            self.lines.iter().map(|l| l.faction.as_str()),
            "Line",
            &mut say,
        );
        repeats(self.roles.iter().map(|r| r.key.as_str()), "role", &mut say);
        let mut seen = BTreeSet::new();
        for name in &self.names {
            if name.name.trim().is_empty() {
                say("a given name is blank".to_string());
            } else if !seen.insert((name.name.as_str(), format!("{:?}", name.heritage))) {
                say(format!(
                    "the given name {} is listed twice for {}",
                    name.name,
                    name.heritage.name()
                ));
            }
        }
        for region in &self.regions {
            for line in &region.lines {
                if self.line(line).is_none() {
                    say(format!(
                        "region {} names the Line {line}, which the lines list lacks",
                        region.key
                    ));
                }
            }
            if !self.names.iter().any(|n| n.heritage == region.heritage) {
                say(format!(
                    "region {} is {}, and no given name is",
                    region.key,
                    region.heritage.name()
                ));
            }
        }
        if self.roles.is_empty() {
            say("there are no roles".to_string());
        }
        for line in &self.dialogue {
            for role in &line.when.role {
                if self.role(role).is_none() {
                    say(format!(
                        "the line {:?} is for the role {role}, which the roles list lacks",
                        line.text
                    ));
                }
            }
            let farewell = line.kind == LineKind::Farewell;
            if farewell != (line.bucket == Bucket::Farewell) {
                say(format!(
                    "the line {:?} needs both the Farewell kind and the Farewell bucket, or neither",
                    line.text
                ));
            }
            if farewell && line.reply.trim().is_empty() {
                say(format!("the farewell {:?} has no reply", line.text));
            }
        }
        if !self
            .dialogue
            .iter()
            .any(|l| l.kind == LineKind::Farewell && l.when == Gate::default())
        {
            say("no farewell suits everyone".to_string());
        }
        if self.suffix_chance > 100 {
            say(format!("suffix_chance is {}, over 100", self.suffix_chance));
        }
        problems
    }

    /// Keys the file names that the world lacks: regions not in
    /// `regions.ron`, Line and role factions not in `factions.ron`, places a
    /// dialogue line names and sites a role names that are not in
    /// `places.ron`.
    pub fn world_problems(&self, world: &World) -> Vec<DataProblem> {
        let region_known = |key: &str| world.regions.iter().any(|r| r.key.key() == key);
        let faction_known = |key: &str| world.faction(&FactionId::new(key)).is_some();
        let place_known = |key: &str| world.places.iter().any(|p| p.key == key);
        let site_known = |key: &str| {
            let mut sites = world.places.iter().flat_map(|p| &p.sites);
            sites.any(|s| s.key == key)
        };
        let mut problems = Vec::new();
        for region in &self.regions {
            if !region_known(&region.key) {
                problems.push(DataProblem(format!(
                    "region {} is not in regions.ron",
                    region.key
                )));
            }
        }
        for line in &self.lines {
            if !faction_known(&line.faction) {
                problems.push(DataProblem(format!(
                    "Line {} is not a faction in factions.ron",
                    line.faction
                )));
            }
        }
        for role in &self.roles {
            if !faction_known(&role.faction) {
                problems.push(DataProblem(format!(
                    "role {} names the faction {}, which factions.ron lacks",
                    role.key, role.faction
                )));
            }
            for site in role.site_keys.iter().filter(|s| !site_known(s)) {
                problems.push(DataProblem(format!(
                    "role {} names the site {site}, which no place has",
                    role.key
                )));
            }
        }
        for line in &self.dialogue {
            for place in line.when.place.iter().filter(|p| !place_known(p)) {
                problems.push(DataProblem(format!(
                    "the line {:?} names the place {place}, which places.ron lacks",
                    line.text
                )));
            }
        }
        problems
    }
}

fn repeats<'a>(keys: impl Iterator<Item = &'a str>, what: &str, say: &mut impl FnMut(String)) {
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key) {
            say(format!("the {what} {key} is listed twice"));
        }
    }
}
