//! The editor's view of `factions.ron`: the file as it is being edited,
//! next to the file as it was saved, with the checks that keep a faction
//! from being deleted or renamed out from under the people who name it.
//! No egui here, so it can be tested.

use std::{collections::BTreeSet, fmt, fs, path::Path};

use varif_core::{
    check_factions_file, factions_file_text, Action, Condition, DialogueTree, FactionEntry,
    FactionId, FactionRole, FactionsFile, PersonFile,
};

use super::logic::{key_problem, people_from};

/// The key of the faction every follower belongs to. It cannot be deleted
/// or renamed.
const PLAYER: &str = "player";

/// The factions file being edited, beside the file as it was saved.
#[derive(Clone, Debug)]
pub struct FactionDoc {
    pub file: FactionsFile,
    /// What is on disk, so the editor can tell when there are unsaved changes.
    pub saved: FactionsFile,
}

/// Why a faction cannot be renamed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameFactionError {
    Player,
    BadKey,
    Taken,
    Unchanged,
    /// The main data file names the faction, and the editor does not edit
    /// that file. Each entry says where.
    NamedInMainFile(Vec<String>),
}

impl fmt::Display for RenameFactionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameFactionError::Player => write!(f, "The player faction cannot be renamed."),
            RenameFactionError::BadKey => write!(
                f,
                "A faction key may only use lowercase letters, digits, - and _."
            ),
            RenameFactionError::Taken => write!(f, "Another faction already has that key."),
            RenameFactionError::Unchanged => write!(f, "That is not a new key."),
            RenameFactionError::NamedInMainFile(places) => write!(
                f,
                "The main data file names this faction, so it cannot be renamed here: {}",
                places.join("; ")
            ),
        }
    }
}

fn names(id: &FactionId, key: &str) -> bool {
    id.key() == key
}

/// Whether the condition, or anything inside it, names the faction.
fn condition_names(condition: &Condition, key: &str) -> bool {
    match condition {
        Condition::All(inner) | Condition::Any(inner) => {
            inner.iter().any(|c| condition_names(c, key))
        }
        Condition::Not(inner) => condition_names(inner, key),
        Condition::About { cond, .. } => condition_names(cond, key),
        Condition::FactionHostility { from, toward, .. } => names(from, key) || names(toward, key),
        Condition::IsFactionHead(faction)
        | Condition::HasRole { faction, .. }
        | Condition::IsWithin(faction)
        | Condition::FactionActive(faction)
        | Condition::OpenCrimes { faction, .. }
        | Condition::PlayerInFaction(faction) => names(faction, key),
        // Every variant is listed, so a new one that carries a faction
        // fails to compile here instead of skipping the check.
        Condition::Always
        | Condition::Attitude(_)
        | Condition::Hostility(_)
        | Condition::Friendliness(_)
        | Condition::Bucket(_)
        | Condition::IsFollower
        | Condition::InParty
        | Condition::Recruitable
        | Condition::Dismissed
        | Condition::PlayerHas { .. }
        | Condition::NpcHas { .. }
        | Condition::CanPay { .. }
        | Condition::AkstadaUp(_)
        | Condition::Tongue(_)
        | Condition::Mythos(_)
        | Condition::KnownFor(_)
        | Condition::HeardTale(_)
        | Condition::Favor { .. }
        | Condition::Adheres(_)
        | Condition::HoldsText(_)
        | Condition::TalkTold(_)
        | Condition::Interpreted { .. }
        | Condition::Flag(_)
        | Condition::HourBetween { .. }
        | Condition::PartyAtSite(_)
        | Condition::QuestAt { .. }
        | Condition::QuestRunning(_)
        | Condition::QuestEnded { .. }
        | Condition::QuestVisited { .. }
        | Condition::ObjectiveDone { .. }
        | Condition::HasTopic(_)
        | Condition::PersonDead(_)
        | Condition::Camp(_)
        | Condition::Knows(_) => false,
    }
}

fn action_names(action: &Action, key: &str) -> bool {
    match action {
        Action::ChangeHostility { from, toward, .. } => names(from, key) || names(toward, key),
        Action::AssignRole { faction, .. }
        | Action::RemoveRole { faction, .. }
        | Action::PardonCrimes(faction)
        | Action::JoinFaction { faction, .. }
        | Action::LeaveFaction(faction) => names(faction, key),
        Action::RecordCrime { .. } => false,
        // Listed in full so a new faction-carrying variant must be handled.
        Action::ChangeAttitude(_)
        | Action::SetAttitude(_)
        | Action::GiveItem { .. }
        | Action::TakeItem { .. }
        | Action::Pay { .. }
        | Action::GrantItem(_)
        | Action::Recruit
        | Action::Dismiss
        | Action::SetReason { .. }
        | Action::SendOut(_)
        | Action::GoOnAlone { .. }
        | Action::GoHome { .. }
        | Action::TeachLitany
        | Action::ShowWares
        | Action::LiftHaunt
        | Action::JoinCaravan { .. }
        | Action::WaitUntil { .. }
        | Action::WoundPlayer(_)
        | Action::RepayDebt
        | Action::AnswerToLaw { .. }
        | Action::StartTale { .. }
        | Action::GraveAct(_)
        | Action::Show(_)
        | Action::Insight(_)
        | Action::GiveUpCaptive { .. }
        | Action::FindTeaching(_)
        | Action::SellCaptive { .. }
        | Action::BuyBack { .. }
        | Action::FindText(_)
        | Action::ScholarTask(_)
        | Action::SetRecruitable(_)
        | Action::SetFlag(_)
        | Action::ClearFlag(_)
        | Action::WriteJournal(_)
        | Action::Reveal(_)
        | Action::Unmark(_)
        | Action::StartQuest(_)
        | Action::SetQuestStage { .. }
        | Action::RevealQuest(_)
        | Action::FailQuest(_)
        | Action::Signal { .. }
        | Action::AddTopic { .. }
        | Action::RemoveTopic { .. }
        | Action::StartCombat => false,
    }
}

fn rename_id(id: &mut FactionId, old: &str, new: &str) -> bool {
    if names(id, old) {
        *id = FactionId::new(new);
        true
    } else {
        false
    }
}

fn rename_in_condition(condition: &mut Condition, old: &str, new: &str) -> bool {
    match condition {
        Condition::All(inner) | Condition::Any(inner) => inner
            .iter_mut()
            .fold(false, |hit, c| rename_in_condition(c, old, new) | hit),
        Condition::Not(inner) => rename_in_condition(inner, old, new),
        Condition::About { cond, .. } => rename_in_condition(cond, old, new),
        Condition::FactionHostility { from, toward, .. } => {
            rename_id(from, old, new) | rename_id(toward, old, new)
        }
        Condition::IsFactionHead(faction)
        | Condition::HasRole { faction, .. }
        | Condition::IsWithin(faction)
        | Condition::FactionActive(faction)
        | Condition::OpenCrimes { faction, .. }
        | Condition::PlayerInFaction(faction) => rename_id(faction, old, new),
        // Listed in full so a new faction-carrying variant must be handled.
        Condition::Always
        | Condition::Attitude(_)
        | Condition::Hostility(_)
        | Condition::Friendliness(_)
        | Condition::Bucket(_)
        | Condition::IsFollower
        | Condition::InParty
        | Condition::Recruitable
        | Condition::Dismissed
        | Condition::PlayerHas { .. }
        | Condition::NpcHas { .. }
        | Condition::CanPay { .. }
        | Condition::AkstadaUp(_)
        | Condition::Tongue(_)
        | Condition::Mythos(_)
        | Condition::KnownFor(_)
        | Condition::HeardTale(_)
        | Condition::Favor { .. }
        | Condition::Adheres(_)
        | Condition::HoldsText(_)
        | Condition::TalkTold(_)
        | Condition::Interpreted { .. }
        | Condition::Flag(_)
        | Condition::HourBetween { .. }
        | Condition::PartyAtSite(_)
        | Condition::QuestAt { .. }
        | Condition::QuestRunning(_)
        | Condition::QuestEnded { .. }
        | Condition::QuestVisited { .. }
        | Condition::ObjectiveDone { .. }
        | Condition::HasTopic(_)
        | Condition::PersonDead(_)
        | Condition::Camp(_)
        | Condition::Knows(_) => false,
    }
}

fn rename_in_tree(tree: &mut DialogueTree, old: &str, new: &str) -> bool {
    let mut hit = false;
    for entry in &mut tree.entries {
        hit |= rename_in_condition(&mut entry.when, old, new);
    }
    for choice in tree.nodes.iter_mut().flat_map(|n| &mut n.choices) {
        hit |= rename_in_condition(&mut choice.when, old, new);
        for action in &mut choice.actions {
            match action {
                Action::ChangeHostility { from, toward, .. } => {
                    hit |= rename_id(from, old, new) | rename_id(toward, old, new);
                }
                Action::AssignRole { faction, .. }
                | Action::RemoveRole { faction, .. }
                | Action::PardonCrimes(faction)
                | Action::JoinFaction { faction, .. }
                | Action::LeaveFaction(faction) => {
                    hit |= rename_id(faction, old, new);
                }
                Action::ChangeAttitude(_)
                | Action::SetAttitude(_)
                | Action::GiveItem { .. }
                | Action::TakeItem { .. }
                | Action::Pay { .. }
                | Action::GrantItem(_)
                | Action::Recruit
                | Action::Dismiss
                | Action::SetReason { .. }
                | Action::SendOut(_)
                | Action::GoOnAlone { .. }
                | Action::GoHome { .. }
                | Action::TeachLitany
                | Action::ShowWares
                | Action::LiftHaunt
                | Action::JoinCaravan { .. }
                | Action::WaitUntil { .. }
                | Action::WoundPlayer(_)
                | Action::RepayDebt
                | Action::AnswerToLaw { .. }
                | Action::StartTale { .. }
                | Action::GraveAct(_)
                | Action::Show(_)
                | Action::Insight(_)
                | Action::GiveUpCaptive { .. }
                | Action::FindTeaching(_)
                | Action::SellCaptive { .. }
                | Action::BuyBack { .. }
                | Action::FindText(_)
                | Action::ScholarTask(_)
                | Action::SetRecruitable(_)
                | Action::SetFlag(_)
                | Action::ClearFlag(_)
                | Action::WriteJournal(_)
                | Action::Reveal(_)
                | Action::Unmark(_)
                | Action::RecordCrime { .. }
                | Action::StartQuest(_)
                | Action::SetQuestStage { .. }
                | Action::RevealQuest(_)
                | Action::FailQuest(_)
                | Action::Signal { .. }
                | Action::AddTopic { .. }
                | Action::RemoveTopic { .. }
                | Action::StartCombat => {}
            }
        }
    }
    hit
}

/// A sentence for each thing in this person that names the faction.
/// `whose` leads each sentence, to say it is the main file's person.
fn person_references(person: &PersonFile, key: &str, whose: &str) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(sheet) = &person.sheet {
        if names(&sheet.primary, key) {
            found.push(format!(
                "{whose}{} has it as their primary faction.",
                person.key
            ));
        }
        if sheet.secondary.iter().any(|f| names(f, key)) {
            found.push(format!(
                "{whose}{} has it as a secondary faction.",
                person.key
            ));
        }
    }
    if let Some(tree) = &person.tree {
        let choices = || tree.nodes.iter().flat_map(|n| &n.choices);
        let in_condition = tree.entries.iter().any(|e| condition_names(&e.when, key))
            || choices().any(|c| condition_names(&c.when, key));
        if in_condition {
            found.push(format!(
                "{whose}{}'s dialogue tests it in a condition.",
                person.key
            ));
        }
        if choices().any(|c| c.actions.iter().any(|a| action_names(a, key))) {
            found.push(format!(
                "{whose}{}'s dialogue changes its hostility.",
                person.key
            ));
        }
    }
    found
}

impl FactionDoc {
    /// A document with nothing unsaved.
    pub fn new(file: FactionsFile) -> FactionDoc {
        FactionDoc {
            saved: file.clone(),
            file,
        }
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.file.factions.iter().position(|f| f.key == key)
    }

    fn unique_key(&self, base: &str) -> String {
        if self.position(base).is_none() {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|key| self.position(key).is_none())
            .expect("some number is free")
    }

    /// Adds a faction with nothing set, and returns its key.
    pub fn new_faction(&mut self) -> String {
        let key = self.unique_key("faction");
        self.file.factions.push(FactionEntry {
            key: key.clone(),
            name: "New faction".to_string(),
            ..FactionEntry::default()
        });
        key
    }

    /// Adds a copy of the faction after it and returns the copy's key. The
    /// copy feels what the original feels, and is felt toward as the
    /// original is. It has no head and no role holders.
    pub fn duplicate(&mut self, key: &str) -> Option<String> {
        let at = self.position(key)?;
        let copy_key = self.unique_key(&format!("{key}-copy"));
        let mut copy = self.file.factions[at].clone();
        copy.key = copy_key.clone();
        copy.name = format!("{} (copy)", copy.name);
        copy.head = None;
        copy.holders.clear();
        for other in &mut self.file.factions {
            if let Some(index) = other.hostility.get(key).copied() {
                other.hostility.insert(copy_key.clone(), index);
            }
        }
        self.file.factions.insert(at + 1, copy);
        Some(copy_key)
    }

    /// The factions file as text with every head and role holder cleared.
    /// Both are people who may live in a people file the main file alone
    /// knows nothing of, and the main file's references do not depend on
    /// them.
    fn headless_text(&self) -> String {
        let mut file = self.file.clone();
        for entry in &mut file.factions {
            entry.head = None;
            entry.holders.clear();
        }
        factions_file_text(&file)
    }

    /// The main file's references to the faction, or why they could not be
    /// found.
    fn main_references(&self, key: &str, main: &str) -> Vec<String> {
        match people_from(main, Some(&self.headless_text()), &[]) {
            Ok(in_main) => in_main
                .iter()
                .flat_map(|p| person_references(p, key, "The main file: "))
                .collect(),
            Err(error) => vec![format!(
                "The main file does not load, so it cannot be checked: {error}"
            )],
        }
    }

    /// A sentence for each thing that names the faction: people, trees,
    /// its head, the main file. Other factions' hostility entries do not
    /// count, since deleting removes them.
    pub fn references(&self, key: &str, main: &str, people: &[PersonFile]) -> Vec<String> {
        let mut found: Vec<String> = people
            .iter()
            .flat_map(|p| person_references(p, key, ""))
            .collect();
        let (primary, secondary) = self.members(key, people);
        // A head who is not a member is a head the file got wrong, and is
        // named so the person is not lost.
        if let Some(head) = self
            .position(key)
            .and_then(|at| self.file.factions[at].head.as_ref())
        {
            if !primary.contains(head) && !secondary.contains(head) {
                found.push(format!("{head} is its head."));
            }
        }
        for child in self
            .file
            .factions
            .iter()
            .filter(|f| f.parent.as_deref() == Some(key))
        {
            found.push(format!("{} is its subfaction.", child.name));
        }
        found.extend(self.main_references(key, main));
        found
    }

    /// Removes the faction and every entry toward it, unless it is the
    /// player's or something still names it. Err holds the reasons.
    pub fn delete(
        &mut self,
        key: &str,
        main: &str,
        people: &[PersonFile],
    ) -> Result<(), Vec<String>> {
        if key == PLAYER {
            return Err(vec!["The player faction cannot be deleted.".to_string()]);
        }
        let Some(at) = self.position(key) else {
            return Err(vec![format!("There is no faction \"{key}\".")]);
        };
        let reasons = self.references(key, main, people);
        if !reasons.is_empty() {
            return Err(reasons);
        }
        self.file.factions.remove(at);
        for other in &mut self.file.factions {
            other.hostility.remove(key);
        }
        Ok(())
    }

    /// Gives the faction a new key everywhere: its own entry, the entries
    /// toward it, and the people's sheets and trees. Returns the keys of the
    /// people changed, who now need saving. Nothing changes on an Err.
    pub fn rename(
        &mut self,
        old: &str,
        new: &str,
        main: &str,
        people: &mut [PersonFile],
    ) -> Result<Vec<String>, RenameFactionError> {
        if old == PLAYER {
            return Err(RenameFactionError::Player);
        }
        if new == old || self.position(old).is_none() {
            return Err(RenameFactionError::Unchanged);
        }
        if key_problem(new).is_some() {
            return Err(RenameFactionError::BadKey);
        }
        // Core's rename merges onto a key that exists, so this must come first.
        if self.position(new).is_some() {
            return Err(RenameFactionError::Taken);
        }
        let in_main = self.main_references(old, main);
        if !in_main.is_empty() {
            return Err(RenameFactionError::NamedInMainFile(in_main));
        }
        for entry in &mut self.file.factions {
            if entry.key == old {
                entry.key = new.to_string();
            }
            if let Some(index) = entry.hostility.remove(old) {
                entry.hostility.insert(new.to_string(), index);
            }
            if entry.parent.as_deref() == Some(old) {
                entry.parent = Some(new.to_string());
            }
        }
        let mut changed = BTreeSet::new();
        for person in people.iter_mut() {
            let mut hit = false;
            if let Some(sheet) = &mut person.sheet {
                hit |= rename_id(&mut sheet.primary, old, new);
                for faction in &mut sheet.secondary {
                    hit |= rename_id(faction, old, new);
                }
            }
            if let Some(tree) = &mut person.tree {
                hit |= rename_in_tree(tree, old, new);
            }
            if hit {
                changed.insert(person.key.clone());
            }
        }
        Ok(people
            .iter()
            .map(|p| p.key.clone())
            .filter(|key| changed.contains(key))
            .collect())
    }

    /// The people with the faction as primary, then as secondary, each in
    /// list order.
    pub fn members(&self, key: &str, people: &[PersonFile]) -> (Vec<String>, Vec<String>) {
        let mut primary = Vec::new();
        let mut secondary = Vec::new();
        for person in people {
            let Some(sheet) = &person.sheet else { continue };
            if names(&sheet.primary, key) {
                primary.push(person.key.clone());
            } else if sheet.secondary.iter().any(|f| names(f, key)) {
                secondary.push(person.key.clone());
            }
        }
        (primary, secondary)
    }

    pub fn set_head(&mut self, key: &str, head: Option<String>) {
        if let Some(at) = self.position(key) {
            self.file.factions[at].head = head;
        }
    }

    /// The key and the keys of every faction below it, following `parent`.
    pub fn subtree(&self, key: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::from([key.to_string()]);
        loop {
            let more: Vec<String> = self
                .file
                .factions
                .iter()
                .filter(|f| !found.contains(&f.key))
                .filter(|f| f.parent.as_ref().is_some_and(|p| found.contains(p)))
                .map(|f| f.key.clone())
                .collect();
            if more.is_empty() {
                return found;
            }
            found.extend(more);
        }
    }

    /// The roles of the faction at `at` as the game will see them: its
    /// set's roles, each replaced by a role of its own with the same key,
    /// then the rest of its own, and a head role if none is named.
    pub fn roles_of(&self, at: usize) -> Vec<FactionRole> {
        let entry = &self.file.factions[at];
        let mut roles: Vec<FactionRole> = entry
            .role_set
            .as_ref()
            .and_then(|set| self.file.role_sets.get(set))
            .cloned()
            .unwrap_or_default();
        for own in &entry.roles {
            match roles.iter_mut().find(|r| r.key == own.key) {
                Some(slot) => *slot = own.clone(),
                None => roles.push(own.clone()),
            }
        }
        if !roles.iter().any(|r| r.head) {
            roles.insert(0, FactionRole::implicit_head());
        }
        roles
    }

    /// Sets `from`'s hostility toward `toward`, one way only.
    pub fn set_hostility(&mut self, from: &str, toward: &str, index: u32) {
        if from == toward {
            return;
        }
        if let Some(at) = self.position(from) {
            self.file.factions[at]
                .hostility
                .insert(toward.to_string(), index);
        }
    }

    /// Takes `from`'s entry toward `toward` away, so the default applies.
    pub fn reset_hostility(&mut self, from: &str, toward: &str) {
        if let Some(at) = self.position(from) {
            self.file.factions[at].hostility.remove(toward);
        }
    }

    /// What is wrong with the file as it stands, as the loader says it.
    pub fn problems(&self, main: &str, people: &[(String, String)]) -> Option<String> {
        check_factions_file(main, &factions_file_text(&self.file), people)
            .err()
            .map(|error| error.to_string())
    }

    pub fn is_dirty(&self) -> bool {
        self.file != self.saved
    }

    /// Writes `factions.ron` into `data_dir`, unless the file has problems.
    pub fn save(
        &mut self,
        data_dir: &Path,
        main: &str,
        people: &[(String, String)],
    ) -> Result<(), String> {
        if let Some(problem) = self.problems(main, people) {
            return Err(problem);
        }
        fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        fs::write(
            data_dir.join("factions.ron"),
            factions_file_text(&self.file),
        )
        .map_err(|e| e.to_string())?;
        self.saved = self.file.clone();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::logic::{people_from, scratch_dir, TEST_MAIN};
    use super::*;
    use varif_core::{
        load_world_with, parse_factions_file, Action, Choice, Compare, Condition, DialogueTree,
        Entry, FactionId, Node, PersonFile,
    };

    const FACTIONS: &str = include_str!("../../../../data/factions.ron");

    /// The game's factions file with its heads and role holders cleared.
    /// They are people in data/people, and these tests load the main file
    /// alone.
    fn doc() -> FactionDoc {
        let mut file = parse_factions_file(FACTIONS).unwrap();
        for entry in &mut file.factions {
            entry.head = None;
            entry.holders.clear();
        }
        FactionDoc::new(file)
    }

    #[test]
    fn a_subtree_follows_parents_down() {
        let doc = doc();
        let below = doc.subtree("province-floyde");
        assert!(below.contains("province-floyde"));
        assert!(below.contains("county-klate"));
        assert!(!below.contains("pynumbra-maphlia"));
        assert!(doc.subtree("umbara").contains("county-klate"));
    }

    #[test]
    fn roles_merge_the_set_with_the_factions_own() {
        let doc = doc();
        let at = doc
            .file
            .factions
            .iter()
            .position(|f| f.key == "county-klate")
            .unwrap();
        let keys: Vec<String> = doc.roles_of(at).iter().map(|r| r.key.0.clone()).collect();
        assert!(keys.contains(&"citizen".to_string()), "{keys:?}");
        assert!(keys.contains(&"senate-voice".to_string()), "{keys:?}");
        assert_eq!(doc.roles_of(at).iter().filter(|r| r.head).count(), 1);
    }

    #[test]
    fn a_parent_cannot_be_deleted_and_renaming_moves_its_children() {
        let mut doc = doc();
        let reasons = doc.references("province-floyde", TEST_MAIN, &[]);
        assert!(
            reasons
                .iter()
                .any(|r| r.contains("Klate County is its subfaction")),
            "{reasons:?}"
        );
        doc.rename("province-floyde", "province-floyd", TEST_MAIN, &mut [])
            .unwrap();
        let klate = doc
            .file
            .factions
            .iter()
            .find(|f| f.key == "county-klate")
            .unwrap();
        assert_eq!(klate.parent.as_deref(), Some("province-floyd"));
    }

    fn people() -> Vec<PersonFile> {
        people_from(TEST_MAIN, Some(&doc().headless_text()), &[]).unwrap()
    }

    fn entry<'a>(doc: &'a FactionDoc, key: &str) -> &'a varif_core::FactionEntry {
        doc.file.factions.iter().find(|e| e.key == key).unwrap()
    }

    fn has(doc: &FactionDoc, key: &str) -> bool {
        doc.file.factions.iter().any(|e| e.key == key)
    }

    /// A person with a tree that names `faction` in a nested condition, or
    /// in an action.
    fn tree_person(key: &str, faction: &str, in_action: bool) -> PersonFile {
        let f = FactionId::new(faction);
        let when = Condition::All(vec![Condition::Not(Box::new(
            Condition::FactionHostility {
                from: f.clone(),
                toward: FactionId::PLAYER,
                cmp: Compare::AtMost(10),
            },
        ))]);
        let actions = if in_action {
            vec![Action::ChangeHostility {
                from: FactionId::PLAYER,
                toward: f,
                by: 5,
            }]
        } else {
            vec![]
        };
        PersonFile {
            key: key.into(),
            name: key.into(),
            tree: Some(DialogueTree {
                entries: vec![Entry {
                    when: if in_action { Condition::Always } else { when },
                    node: "a".into(),
                }],
                nodes: vec![Node {
                    key: "a".into(),
                    line: "hi".into(),
                    sprite: None,
                    choices: vec![Choice {
                        text: "ok".into(),
                        when: Condition::Always,
                        actions,
                        next: None,
                    }],
                    hub: false,
                    by: None,
                }],
            }),
            ..PersonFile::default()
        }
    }

    #[test]
    fn new_faction_gets_a_unique_key_and_the_default_both_ways() {
        let mut d = doc();
        assert_eq!(d.new_faction(), "faction");
        assert_eq!(d.new_faction(), "faction-2");
        let e = entry(&d, "faction");
        assert_eq!(e.name, "New faction");
        assert!(!e.joinable && e.head.is_none() && e.hostility.is_empty());
        assert!(d
            .file
            .factions
            .iter()
            .all(|f| !f.hostility.contains_key("faction")));
        assert!(d.is_dirty());
    }

    #[test]
    fn duplicate_copies_hostility_both_ways_and_not_the_head() {
        let mut d = doc();
        d.set_head("bandit", Some("someone".into()));
        let copy = d.duplicate("bandit").unwrap();
        assert_ne!(copy, "bandit");
        let (orig, dup) = (entry(&d, "bandit").clone(), entry(&d, &copy).clone());
        assert_eq!(dup.name, "Bandit (copy)");
        assert_eq!(dup.joinable, orig.joinable);
        assert_eq!(dup.notes, orig.notes);
        assert_eq!(dup.head, None);
        assert_eq!(dup.hostility, orig.hostility);
        for other in &d.file.factions {
            if other.key != "bandit" && other.key != copy {
                assert_eq!(
                    other.hostility.get(&copy),
                    other.hostility.get("bandit"),
                    "{} toward the copy",
                    other.key
                );
            }
        }
        assert!(d.duplicate("nothing").is_none());
    }

    #[test]
    fn delete_removes_the_faction_and_every_entry_toward_it() {
        let mut d = doc();
        let key = d.new_faction();
        d.set_hostility("bandit", &key, 7);
        d.set_hostility(&key, "bandit", 9);
        d.delete(&key, TEST_MAIN, &people()).unwrap();
        assert!(!has(&d, &key));
        assert!(d
            .file
            .factions
            .iter()
            .all(|f| !f.hostility.contains_key(&key)));
    }

    /// Delete is refused, and the faction kept, for the player and while a
    /// person's sheet, a person's tree (in a condition or an action) or a
    /// head elsewhere names the faction.
    #[test]
    fn delete_is_refused_for_player_or_while_anything_names_it() {
        let mut d = doc();
        assert!(d.delete("player", TEST_MAIN, &people()).is_err());
        assert!(has(&d, "player"));

        let reasons = d.delete("ecumenci", TEST_MAIN, &people()).unwrap_err();
        assert!(!reasons.is_empty());
        assert!(has(&d, "ecumenci"));

        let key = d.new_faction();
        let key2 = d.new_faction();
        for (faction, in_action) in [(&key, false), (&key2, true)] {
            let mut people = people();
            people.push(tree_person("talker", faction, in_action));
            let reasons = d.delete(faction, TEST_MAIN, &people).unwrap_err();
            assert!(reasons.iter().any(|r| r.contains("talker")), "{reasons:?}");
            assert!(has(&d, faction));
        }

        let mut people = people();
        let mut head = people.remove(0);
        let sheet = head.sheet.as_mut().unwrap();
        sheet.primary = FactionId::new(key.clone());
        sheet.secondary.clear();
        let head_key = head.key.clone();
        people.push(head);
        d.set_head(&key, Some(head_key.clone()));
        let reasons = d.delete(&key, TEST_MAIN, &people).unwrap_err();
        assert!(reasons.iter().any(|r| r.contains(&head_key)), "{reasons:?}");
        assert!(has(&d, &key));
    }

    #[test]
    fn rename_rewrites_people_and_entries_and_lists_who_needs_saving() {
        let mut d = doc();
        let key = d.new_faction();
        d.set_hostility("bandit", &key, 7);
        d.set_hostility(&key, "bandit", 9);
        let mut people = people();
        people[0].sheet.as_mut().unwrap().primary = FactionId::new(key.clone());
        people[1].sheet.as_mut().unwrap().secondary = vec![FactionId::new(key.clone())];
        people.push(tree_person("talker", &key, true));
        let changed = d.rename(&key, "guild", TEST_MAIN, &mut people).unwrap();
        let expect = vec![
            people[0].key.clone(),
            people[1].key.clone(),
            "talker".to_string(),
        ];
        assert_eq!(changed, expect);
        assert!(!has(&d, &key) && has(&d, "guild"));
        assert_eq!(entry(&d, "bandit").hostility.get("guild"), Some(&7));
        assert_eq!(entry(&d, "guild").hostility.get("bandit"), Some(&9));
        assert!(!entry(&d, "bandit").hostility.contains_key(&key));
        assert_eq!(people[0].sheet.as_ref().unwrap().primary.key(), "guild");
        assert_eq!(
            people[1].sheet.as_ref().unwrap().secondary[0].key(),
            "guild"
        );
        let text = varif_core::person_file_text(people.last().unwrap());
        assert!(text.contains("guild") && !text.contains(&format!("\"{key}\"")));
        // Nothing names the old key now; the new one is named.
        assert!(d.references(&key, TEST_MAIN, &people).is_empty());
        assert!(!d.references("guild", TEST_MAIN, &people).is_empty());
    }

    /// Rename refuses the player, a bad, taken or unchanged key, and a
    /// faction the main file names, and changes nothing when it refuses.
    #[test]
    fn rename_refuses_and_changes_nothing() {
        let mut d = doc();
        let key = d.new_faction();
        let before = d.file.clone();
        let mut people = people();
        let before_people = people.clone();
        let mut go = |old: &str, new: &str| d.rename(old, new, TEST_MAIN, &mut people);
        assert_eq!(go("player", "p2"), Err(RenameFactionError::Player));
        assert_eq!(go(&key, "Bad Key"), Err(RenameFactionError::BadKey));
        assert_eq!(go(&key, ""), Err(RenameFactionError::BadKey));
        assert_eq!(go(&key, "bandit"), Err(RenameFactionError::Taken));
        assert_eq!(go(&key, &key), Err(RenameFactionError::Unchanged));
        assert!(matches!(
            go("ecumenci", "ecumene"),
            Err(RenameFactionError::NamedInMainFile(_))
        ));
        assert!(!RenameFactionError::Taken.to_string().is_empty());
        assert_eq!(d.file, before);
        assert_eq!(people, before_people);
    }

    #[test]
    fn members_split_primary_and_secondary() {
        let d = doc();
        let people = people();
        let (primary, secondary) = d.members("ecumenci", &people);
        let want_primary: Vec<_> = people
            .iter()
            .filter(|p| {
                p.sheet
                    .as_ref()
                    .is_some_and(|s| s.primary.key() == "ecumenci")
            })
            .map(|p| p.key.clone())
            .collect();
        assert!(!want_primary.is_empty());
        assert_eq!(primary, want_primary);
        assert!(secondary.iter().all(|k| !primary.contains(k)));
    }

    #[test]
    fn save_is_refused_on_a_problem_and_writes_a_file_that_loads() {
        let dir = scratch_dir();
        let mut d = doc();
        // A hostility entry toward a faction that is not there.
        d.file.factions[0].hostility.insert("ghost".into(), 5);
        assert!(d.problems(TEST_MAIN, &[]).is_some());
        assert!(d.save(&dir, TEST_MAIN, &[]).is_err());
        assert!(!dir.join("factions.ron").exists());
        assert!(d.is_dirty());

        d.file.factions[0].hostility.remove("ghost");
        let key = d.new_faction();
        d.set_hostility(&key, "bandit", 3);
        assert!(d.problems(TEST_MAIN, &[]).is_none());
        d.save(&dir, TEST_MAIN, &[]).unwrap();
        assert!(!d.is_dirty());
        let text = std::fs::read_to_string(dir.join("factions.ron")).unwrap();
        let world = load_world_with(TEST_MAIN, Some(&text), &[]).unwrap();
        assert!(world.factions.iter().any(|f| f.id.key() == key));
        assert_eq!(
            world.hostility_toward(&FactionId::new(key), &FactionId::BANDIT),
            3
        );
    }
}
