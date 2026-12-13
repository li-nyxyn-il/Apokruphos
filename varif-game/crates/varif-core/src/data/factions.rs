//! The factions file: its format, reading, and resolving it into factions.

use super::*;

/// The factions file as it is written: the table of factions, their heads,
/// and the hostility each holds toward the others. This is the type an
/// editor reads and writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionsFile {
    pub factions: Vec<FactionEntry>,
    /// The hostility of any pair no entry names.
    #[serde(default = "fifty")]
    pub default_hostility: u32,
    /// Roles shared by every faction that names the set, by set name, such
    /// as `county`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub role_sets: BTreeMap<String, Vec<FactionRole>>,
    /// The kinds of crime, with their severity and how fast they fade.
    /// Empty means [`default_crime_kinds`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crime_kinds: Vec<CrimeKind>,
}

/// One faction in the factions file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionEntry {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub joinable: bool,
    /// The key of the person who leads the faction: the holder of its head
    /// role. The same as naming them under `holders`.
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "is_other")]
    pub kind: FactionKind,
    /// The key of the faction this one is a subfaction of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The name of the role set in `role_sets` this faction's roles start
    /// from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_set: Option<String>,
    /// Roles of this faction's own. One with the key of a role from the set
    /// replaces it, so a faction can change a shared role's weight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<FactionRole>,
    /// Who holds each role at the start, by role key, as person keys.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub holders: BTreeMap<String, Vec<String>>,
    /// Percent of its grievance that reaches its parent. `None` for the
    /// default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_share: Option<Share>,
    /// Percent of its own grievance that reaches each child. `None` for the
    /// default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_share: Option<Share>,
    /// Whether the faction is in play at the start.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub active: bool,
    /// Whether its members may yield in a fight. `None` to go by its
    /// parent; yes when no faction above says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surrender: Option<bool>,
    /// What it does with those it beats in a fight. `None` to go by its
    /// parent; [`crate::combat::DefeatTable::default`] when no faction
    /// above says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defeat: Option<crate::combat::DefeatTable>,
    /// This faction's hostility toward each faction named, by key.
    #[serde(default)]
    pub hostility: BTreeMap<String, u32>,
}

impl Default for FactionEntry {
    fn default() -> FactionEntry {
        FactionEntry {
            key: String::new(),
            name: String::new(),
            joinable: false,
            head: None,
            notes: String::new(),
            kind: FactionKind::Other,
            parent: None,
            role_set: None,
            roles: Vec::new(),
            holders: BTreeMap::new(),
            parent_share: None,
            child_share: None,
            active: true,
            surrender: None,
            defeat: None,
            hostility: BTreeMap::new(),
        }
    }
}

pub(super) fn is_other(kind: &FactionKind) -> bool {
    *kind == FactionKind::Other
}

pub(super) fn yes() -> bool {
    true
}

pub(super) fn is_true(value: &bool) -> bool {
    *value
}

pub(super) fn fifty() -> u32 {
    50
}

/// Reads the text of a factions file, without checking what it says.
pub fn parse_factions_file(text: &str) -> Result<FactionsFile, DataError> {
    ron::from_str(text).map_err(|e| DataError::FactionsParse(e.to_string()))
}

/// The text of a factions file, in pretty RON. `load_world_with` reads it
/// back unchanged.
pub fn factions_file_text(file: &FactionsFile) -> String {
    ron::ser::to_string_pretty(file, ron::ser::PrettyConfig::default())
        .expect("a factions file is plain data and always serialises")
}

/// Reads `factions.ron` from the folder of `data_file`. `None` when the
/// file is not there, since the factions file is optional.
pub fn read_factions_file(data_file: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(data_file.with_file_name("factions.ron")) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The factions file once it has been checked.
pub(super) struct FactionTable {
    pub(super) factions: Vec<Faction>,
    pub(super) hostility: Hostility,
    /// Each role held at the start: faction, role, and the person's key.
    /// The head role's holder becomes the faction's head.
    pub(super) holders: Vec<(FactionId, RoleId, String)>,
    pub(super) crime_kinds: Vec<CrimeKind>,
    /// True for the four old factions used when there is no factions file,
    /// and for a factions file that names no county (one written before
    /// counties, such as the editor's start from the old factions). A world
    /// built on such a table has no counties, so places' counties are
    /// dropped rather than refused.
    pub(super) legacy: bool,
}

impl FactionTable {
    pub(super) fn legacy() -> FactionTable {
        FactionTable {
            factions: legacy_factions(),
            hostility: Hostility::legacy(),
            holders: Vec::new(),
            crime_kinds: default_crime_kinds(),
            legacy: true,
        }
    }

    pub(super) fn ids(&self) -> Vec<FactionId> {
        self.factions.iter().map(|f| f.id.clone()).collect()
    }
}

/// Place and site keys: lower-case letters, digits and `-`, and not empty.
pub(super) fn good_place_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub(super) fn good_faction_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Reads the factions file and checks it by itself: keys, names, the
/// `player` faction, and the hostility entries.
pub(super) fn parse_factions(text: &str) -> Result<FactionTable, DataError> {
    let file = parse_factions_file(text)?;
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for entry in &file.factions {
        if !good_faction_key(&entry.key) {
            return Err(DataError::BadFactionKey(entry.key.clone()));
        }
        if !keys.insert(&entry.key) {
            return Err(DataError::DuplicateFaction(entry.key.clone()));
        }
        if entry.name.trim().is_empty() {
            return Err(DataError::BlankFactionName(entry.key.clone()));
        }
    }
    match file
        .factions
        .iter()
        .find(|f| f.key == FactionId::PLAYER.key())
    {
        None => return Err(DataError::NoPlayerFaction),
        Some(entry) if entry.joinable => return Err(DataError::PlayerJoinable),
        Some(_) => {}
    }
    if file.default_hostility > MAX_HOSTILITY {
        return Err(DataError::HostilityOutOfRange {
            from: "the default".to_string(),
            toward: "the default".to_string(),
            index: file.default_hostility,
        });
    }
    let mut hostility = Hostility::new(file.default_hostility);
    for entry in &file.factions {
        for (toward, index) in &entry.hostility {
            if !keys.contains(toward.as_str()) {
                return Err(DataError::UnknownFaction {
                    owner: format!("{} hostility", entry.key),
                    key: toward.clone(),
                });
            }
            if !(MIN_HOSTILITY..=MAX_HOSTILITY).contains(index) {
                return Err(DataError::HostilityOutOfRange {
                    from: entry.key.clone(),
                    toward: toward.clone(),
                    index: *index,
                });
            }
            hostility.set(&FactionId::new(&entry.key), &FactionId::new(toward), *index);
        }
    }
    let crime_kinds = check_crime_kinds(&file.crime_kinds)?;
    let mut factions = Vec::with_capacity(file.factions.len());
    let mut holders = Vec::new();
    for entry in &file.factions {
        let faction = resolve_faction(entry, &file.role_sets, &keys)?;
        holders.extend(entry_holders(entry, &faction)?);
        factions.push(faction);
    }
    check_parent_chains(&factions)?;
    let legacy = !factions.iter().any(|f| f.kind == FactionKind::County);
    Ok(FactionTable {
        factions,
        hostility,
        holders,
        crime_kinds,
        legacy,
    })
}

pub(super) fn faction_problem(faction: &str, problem: impl Into<String>) -> DataError {
    DataError::FactionProblem {
        faction: faction.to_string(),
        problem: problem.into(),
    }
}

/// Builds a faction from its entry: its role set and extras merged, its
/// parent and shares checked.
pub(super) fn resolve_faction(
    entry: &FactionEntry,
    role_sets: &BTreeMap<String, Vec<FactionRole>>,
    keys: &BTreeSet<&str>,
) -> Result<Faction, DataError> {
    let key = entry.key.as_str();
    let mut roles: Vec<FactionRole> = match &entry.role_set {
        Some(set) => role_sets
            .get(set)
            .ok_or_else(|| {
                faction_problem(
                    key,
                    format!("names the role set \"{set}\", which does not exist"),
                )
            })?
            .clone(),
        None => Vec::new(),
    };
    let set_len = roles.len();
    // The set itself must not repeat a key.
    for (i, role) in roles.iter().enumerate() {
        if roles[..i].iter().any(|r| r.key == role.key) {
            return Err(faction_problem(
                key,
                format!("its role set repeats the role \"{}\"", role.key.key()),
            ));
        }
    }
    for (i, extra) in entry.roles.iter().enumerate() {
        if entry.roles[..i].iter().any(|r| r.key == extra.key) {
            return Err(faction_problem(
                key,
                format!("lists the role \"{}\" twice", extra.key.key()),
            ));
        }
        match roles[..set_len].iter().position(|r| r.key == extra.key) {
            Some(index) => roles[index] = extra.clone(),
            None => roles.push(extra.clone()),
        }
    }
    for role in &roles {
        if !good_faction_key(role.key.key()) {
            return Err(faction_problem(
                key,
                format!(
                    "the role key \"{}\" is not valid: use lower-case letters, digits, _ and -",
                    role.key.key()
                ),
            ));
        }
        if role.name.trim().is_empty() {
            return Err(faction_problem(
                key,
                format!("the role \"{}\" has no name", role.key.key()),
            ));
        }
        if role.head && !role.unique {
            return Err(faction_problem(
                key,
                format!("the head role \"{}\" must be unique", role.key.key()),
            ));
        }
    }
    if roles.iter().filter(|r| r.head).count() > 1 {
        return Err(faction_problem(key, "has more than one head role"));
    }
    if roles.iter().filter(|r| r.default).count() > 1 {
        return Err(faction_problem(key, "has more than one default role"));
    }
    let parent = match &entry.parent {
        Some(parent) if parent == key => {
            return Err(faction_problem(key, "is its own parent"));
        }
        Some(parent) if !keys.contains(parent.as_str()) => {
            return Err(DataError::UnknownFaction {
                owner: format!("{key} parent"),
                key: parent.clone(),
            });
        }
        Some(parent) => Some(FactionId::new(parent)),
        None => None,
    };
    if let Some(problem) = entry.defeat.as_ref().and_then(|t| t.problem()) {
        return Err(faction_problem(key, format!("defeat table: {problem}")));
    }
    if entry.defeat.as_ref().is_some_and(|t| t.haunts()) {
        return Err(faction_problem(
            key,
            "defeat table: only a spirit can give Haunt".to_string(),
        ));
    }
    let parent_share = entry.parent_share.unwrap_or(DEFAULT_PARENT_SHARE);
    let child_share = entry.child_share.unwrap_or(DEFAULT_CHILD_SHARE);
    for share in [parent_share, child_share] {
        if share > 100 {
            return Err(faction_problem(
                key,
                format!("a share of {share} is more than 100 percent"),
            ));
        }
    }
    Ok(Faction {
        id: FactionId::new(key),
        name: entry.name.clone(),
        joinable: entry.joinable,
        notes: entry.notes.clone(),
        kind: entry.kind,
        parent,
        roles,
        parent_share,
        child_share,
        active: entry.active,
        surrender: entry.surrender,
        defeat: entry.defeat.clone(),
    })
}

/// The starting holders an entry names, `head` included, checked against
/// the faction's roles. People are checked once the people are loaded.
pub(super) fn entry_holders(
    entry: &FactionEntry,
    faction: &Faction,
) -> Result<Vec<(FactionId, RoleId, String)>, DataError> {
    let key = entry.key.as_str();
    let mut held: BTreeMap<RoleId, Vec<String>> = BTreeMap::new();
    for (role, people) in &entry.holders {
        held.entry(RoleId::new(role))
            .or_default()
            .extend(people.iter().cloned());
    }
    if let Some(head) = &entry.head {
        let list = held.entry(faction.head_role()).or_default();
        if !list.contains(head) {
            list.push(head.clone());
        }
    }
    let mut out = Vec::new();
    for (role, people) in held {
        let Some(def) = faction.role(&role) else {
            return Err(faction_problem(
                key,
                format!(
                    "gives holders to the role \"{}\", which it does not have",
                    role.key()
                ),
            ));
        };
        for (i, person) in people.iter().enumerate() {
            if people[..i].contains(person) {
                return Err(faction_problem(
                    key,
                    format!("lists \"{person}\" twice as holder of \"{}\"", role.key()),
                ));
            }
        }
        if def.unique && people.len() > 1 {
            return Err(faction_problem(
                key,
                format!(
                    "the role \"{}\" is unique but has {} holders",
                    role.key(),
                    people.len()
                ),
            ));
        }
        for person in people {
            out.push((faction.id.clone(), role.clone(), person));
        }
    }
    Ok(out)
}

/// Refuses a parent chain that loops back on itself.
pub(super) fn check_parent_chains(factions: &[Faction]) -> Result<(), DataError> {
    let parents: BTreeMap<&FactionId, &FactionId> = factions
        .iter()
        .filter_map(|f| Some((&f.id, f.parent.as_ref()?)))
        .collect();
    for faction in factions {
        let mut seen = BTreeSet::new();
        let mut at = &faction.id;
        while let Some(parent) = parents.get(at) {
            if !seen.insert(*parent) || *parent == &faction.id {
                return Err(faction_problem(
                    faction.id.key(),
                    "its chain of parents loops",
                ));
            }
            at = parent;
        }
    }
    Ok(())
}

/// Checks the crime kinds of a factions file. Empty gives the defaults.
pub(super) fn check_crime_kinds(kinds: &[CrimeKind]) -> Result<Vec<CrimeKind>, DataError> {
    if kinds.is_empty() {
        return Ok(default_crime_kinds());
    }
    for (i, kind) in kinds.iter().enumerate() {
        let problem = |p: String| faction_problem("crime kinds", p);
        if !good_faction_key(&kind.key) {
            return Err(problem(format!(
                "the crime kind key \"{}\" is not valid",
                kind.key
            )));
        }
        if kinds[..i].iter().any(|k| k.key == kind.key) {
            return Err(problem(format!(
                "two crime kinds share the key \"{}\"",
                kind.key
            )));
        }
        if kind.name.trim().is_empty() {
            return Err(problem(format!(
                "the crime kind \"{}\" has no name",
                kind.key
            )));
        }
        if kind.half_life_days == 0 {
            return Err(problem(format!(
                "the crime kind \"{}\" has a half-life of 0 days",
                kind.key
            )));
        }
    }
    Ok(kinds.to_vec())
}

/// Loads the main file with `factions` as the factions file, and reports
/// what is wrong. This is the editor's gate before it writes the factions
/// file: every sheet, tree and head is checked against it.
pub fn check_factions_file(
    main: &str,
    factions: &str,
    people: &[(String, String)],
) -> Result<(), DataError> {
    load_world_with(main, Some(factions), people).map(|_| ())
}
