//! The Dialogue tab: the entries that open the conversation, the nodes of
//! the tree, and for each node its line, sprite and choices.
//!
//! Every change to the tree's shape goes through the plain functions at the
//! top of this file, which are tested without a screen.

use super::{
    action,
    condition::{self, ConditionContext},
    widgets::key_combo,
    EditorContext,
};
use bevy_egui::egui;
use std::fmt;
use varif_core::{
    default_tree, unreachable_nodes, Action, Bucket, Choice, Condition, DialogueLine, DialogueTree,
    Entry, Node, PersonFile,
};

/// The key of the first node of a new tree.
const START_KEY: &str = "start";
/// The key a new node starts with, made unique if it is taken.
const NODE_KEY: &str = "node";

/// A tree with one node, "start", and an entry that always opens it.
pub fn new_tree() -> DialogueTree {
    DialogueTree {
        entries: vec![Entry {
            when: Condition::Always,
            node: START_KEY.to_string(),
        }],
        nodes: vec![Node {
            key: START_KEY.to_string(),
            line: String::new(),
            sprite: None,
            choices: Vec::new(),
            hub: false,
            by: None,
        }],
    }
}

/// Gives `file` the default tree of the general lines and its own, as the
/// game would use for them, and clears its own flat lines, which are now in
/// the tree. Farewells aren't part of a tree, so those stay. A file with no
/// lines for a tree gets [`new_tree`].
pub fn tree_from_default(file: &mut PersonFile, general: &[DialogueLine]) {
    let lines: Vec<DialogueLine> = general
        .iter()
        .chain(&file.dialogue)
        .filter(|line| line.bucket != Bucket::Farewell)
        .cloned()
        .collect();
    file.tree = Some(if lines.is_empty() {
        new_tree()
    } else {
        default_tree(&lines)
    });
    file.dialogue.retain(|line| line.bucket == Bucket::Farewell);
}

/// `base` if no node has it, otherwise `base-2`, `base-3` and so on.
pub fn unique_node_key(tree: &DialogueTree, base: &str) -> String {
    if tree.node(base).is_none() {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|key| tree.node(key).is_none())
        .expect("there are always more numbers")
}

/// Adds an empty node with a fresh key and returns the key.
pub fn add_node(tree: &mut DialogueTree) -> String {
    let key = unique_node_key(tree, NODE_KEY);
    tree.nodes.push(Node {
        key: key.clone(),
        line: String::new(),
        sprite: None,
        choices: Vec::new(),
        hub: false,
        by: None,
    });
    key
}

/// Why a rename was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameError {
    Empty,
    Taken,
    Missing,
}

impl fmt::Display for RenameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameError::Empty => write!(f, "A node key cannot be empty."),
            RenameError::Taken => write!(f, "Another node already has that key."),
            RenameError::Missing => write!(f, "That node is gone."),
        }
    }
}

/// Gives the node `old` the key `new` (spaces at the ends are dropped) and
/// rewrites every entry and every choice that led to it. Returns the key
/// now in use. Renaming to the same key does nothing.
pub fn rename_node(tree: &mut DialogueTree, old: &str, new: &str) -> Result<String, RenameError> {
    let new = new.trim();
    if tree.node(old).is_none() {
        return Err(RenameError::Missing);
    }
    if new.is_empty() {
        return Err(RenameError::Empty);
    }
    if new == old {
        return Ok(new.to_string());
    }
    if tree.node(new).is_some() {
        return Err(RenameError::Taken);
    }
    for node in &mut tree.nodes {
        if node.key == old {
            node.key = new.to_string();
        }
        for choice in &mut node.choices {
            if choice.next.as_deref() == Some(old) {
                choice.next = Some(new.to_string());
            }
        }
    }
    for entry in &mut tree.entries {
        if entry.node == old {
            entry.node = new.to_string();
        }
    }
    Ok(new.to_string())
}

/// What deleting a node does to the rest of the tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fallout {
    /// Choices elsewhere that led to the node and now end the conversation.
    pub links_ended: usize,
    /// Entries that opened at the node and are removed.
    pub entries_removed: usize,
}

/// What deleting `key` would do, without doing it.
pub fn fallout_of_delete(tree: &DialogueTree, key: &str) -> Fallout {
    Fallout {
        links_ended: tree
            .nodes
            .iter()
            .filter(|node| node.key != key)
            .flat_map(|node| &node.choices)
            .filter(|choice| choice.next.as_deref() == Some(key))
            .count(),
        entries_removed: tree.entries.iter().filter(|e| e.node == key).count(),
    }
}

/// Removes the node. Choices elsewhere that led to it become "End" and
/// entries that opened at it are removed. Returns what that cost.
pub fn delete_node(tree: &mut DialogueTree, key: &str) -> Fallout {
    let fallout = fallout_of_delete(tree, key);
    tree.nodes.retain(|node| node.key != key);
    for node in &mut tree.nodes {
        for choice in &mut node.choices {
            if choice.next.as_deref() == Some(key) {
                choice.next = None;
            }
        }
    }
    tree.entries.retain(|entry| entry.node != key);
    fallout
}

/// Adds an entry that always holds and opens at the first node. Does
/// nothing, and returns false, when the tree has no nodes.
pub fn add_entry(tree: &mut DialogueTree) -> bool {
    let Some(first) = tree.nodes.first() else {
        return false;
    };
    tree.entries.push(Entry {
        when: Condition::Always,
        node: first.key.clone(),
    });
    true
}

pub fn remove_entry(tree: &mut DialogueTree, index: usize) {
    if index < tree.entries.len() {
        tree.entries.remove(index);
    }
}

/// Moves an entry one place earlier (`-1`) or later (`1`). Returns false
/// at either end.
pub fn move_entry(tree: &mut DialogueTree, index: usize, by: isize) -> bool {
    let Some(target) = index.checked_add_signed(by) else {
        return false;
    };
    if index >= tree.entries.len() || target >= tree.entries.len() {
        return false;
    }
    tree.entries.swap(index, target);
    true
}

/// A new choice: always offered, saying nothing, ending the conversation.
pub fn add_choice(node: &mut Node) {
    node.choices.push(Choice {
        text: String::new(),
        when: Condition::Always,
        actions: Vec::new(),
        next: None,
    });
}

pub fn remove_choice(node: &mut Node, index: usize) {
    if index < node.choices.len() {
        node.choices.remove(index);
    }
}

/// What the tab remembers between frames, per person.
#[derive(Clone, Default)]
struct UiState {
    selected: Option<String>,
    /// The key being typed in the rename box, and the node it was started for.
    rename: String,
    rename_for: String,
    /// The node whose delete is waiting for a yes.
    confirm_delete: Option<String>,
    message: String,
}

/// A change to the tree's shape, collected while drawing and made after.
enum Op {
    Select(String),
    AddNode,
    Rename(String, String),
    AskDelete(String),
    ConfirmDelete(String),
    CancelDelete,
    AddEntry,
    RemoveEntry(usize),
    MoveEntry(usize, isize),
}

pub fn ui(ui: &mut egui::Ui, file: &mut PersonFile, context: &EditorContext) {
    let Some(tree) = file.tree.as_mut() else {
        ui.label(
            "This person has no dialogue tree of their own. They talk through a \
             default one: a start node offering the general lines and their own.",
        );
        if ui.button("Create tree from the default").clicked() {
            tree_from_default(file, &context.general);
        }
        return;
    };

    let sites = context
        .places
        .iter()
        .find(|(key, _, _)| key == &file.at)
        .map(|(_, _, sites)| sites.clone())
        .unwrap_or_default();
    let cctx = ConditionContext {
        sites,
        factions: context.factions.clone(),
    };
    let sprites: Vec<(String, String)> = file
        .sprites
        .iter()
        .map(|sprite| (sprite.name.clone(), sprite.name.clone()))
        .collect();

    let state_id = egui::Id::new(("dialogue_ui", file.key.as_str()));
    let mut state: UiState = ui
        .data_mut(|data| data.get_temp(state_id))
        .unwrap_or_default();
    if state
        .selected
        .as_deref()
        .is_some_and(|key| tree.node(key).is_none())
    {
        state.selected = None;
    }

    let keys: Vec<String> = tree.nodes.iter().map(|node| node.key.clone()).collect();
    let unreachable = unreachable_nodes(tree);
    let mut ops: Vec<Op> = Vec::new();

    entries_section(ui, tree, &keys, &cctx, &mut ops);
    ui.separator();
    ui.heading("Nodes");
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(190.0);
            node_list(ui, &keys, &unreachable, &state, &mut ops);
        });
        ui.separator();
        ui.vertical(|ui| {
            let selected = state.selected.clone();
            match selected.and_then(|key| tree.nodes.iter().position(|n| n.key == key)) {
                Some(at) => {
                    let fallout = fallout_of_delete(tree, &tree.nodes[at].key);
                    let node = &mut tree.nodes[at];
                    ui.push_id(node.key.clone(), |ui| {
                        node_editor(
                            ui, node, &keys, &sprites, &cctx, &mut state, fallout, &mut ops,
                        );
                    });
                }
                None => {
                    ui.weak("Pick a node on the left, or add one.");
                }
            }
        });
    });

    for op in ops {
        apply(op, tree, &mut state);
    }
    ui.data_mut(|data| data.insert_temp(state_id, state));
}

fn apply(op: Op, tree: &mut DialogueTree, state: &mut UiState) {
    match op {
        Op::Select(key) => {
            state.message.clear();
            state.confirm_delete = None;
            state.selected = Some(key);
        }
        Op::AddNode => {
            state.message.clear();
            state.selected = Some(add_node(tree));
        }
        Op::Rename(old, new) => match rename_node(tree, &old, &new) {
            Ok(key) => {
                state.message.clear();
                state.rename = key.clone();
                state.rename_for = key.clone();
                state.selected = Some(key);
            }
            Err(error) => state.message = error.to_string(),
        },
        Op::AskDelete(key) => state.confirm_delete = Some(key),
        Op::ConfirmDelete(key) => {
            let fallout = delete_node(tree, &key);
            state.confirm_delete = None;
            state.selected = None;
            state.message = format!(
                "Deleted {key}: {} link(s) now end the conversation, {} entry(ies) removed.",
                fallout.links_ended, fallout.entries_removed
            );
        }
        Op::CancelDelete => state.confirm_delete = None,
        Op::AddEntry => {
            add_entry(tree);
        }
        Op::RemoveEntry(index) => remove_entry(tree, index),
        Op::MoveEntry(index, by) => {
            move_entry(tree, index, by);
        }
    }
}

fn entries_section(
    ui: &mut egui::Ui,
    tree: &mut DialogueTree,
    keys: &[String],
    cctx: &ConditionContext,
    ops: &mut Vec<Op>,
) {
    ui.heading("Entries");
    ui.label("First that holds wins.");
    let count = tree.entries.len();
    for (index, entry) in tree.entries.iter_mut().enumerate() {
        ui.push_id(("entry", index), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}.", index + 1));
                    if ui.add_enabled(index > 0, egui::Button::new("Up")).clicked() {
                        ops.push(Op::MoveEntry(index, -1));
                    }
                    if ui
                        .add_enabled(index + 1 < count, egui::Button::new("Down"))
                        .clicked()
                    {
                        ops.push(Op::MoveEntry(index, 1));
                    }
                    if ui.button("Remove").clicked() {
                        ops.push(Op::RemoveEntry(index));
                    }
                    ui.label("opens at");
                    node_picker(ui, "entry_node", &mut entry.node, keys);
                });
                ui.horizontal_top(|ui| {
                    ui.label("when");
                    ui.vertical(|ui| condition::ui(ui, "when", &mut entry.when, cctx));
                });
            });
        });
    }
    if ui
        .add_enabled(!keys.is_empty(), egui::Button::new("Add entry"))
        .clicked()
    {
        ops.push(Op::AddEntry);
    }
    if count == 0 {
        ui.colored_label(
            egui::Color32::YELLOW,
            "With no entries nobody can start this conversation.",
        );
    }
}

fn node_list(
    ui: &mut egui::Ui,
    keys: &[String],
    unreachable: &[String],
    state: &UiState,
    ops: &mut Vec<Op>,
) {
    for key in keys {
        let mut label = key.clone();
        if unreachable.contains(key) {
            label.push_str(" (unreachable)");
        }
        let chosen = state.selected.as_deref() == Some(key.as_str());
        if ui.selectable_label(chosen, label).clicked() {
            ops.push(Op::Select(key.clone()));
        }
    }
    if ui.button("Add node").clicked() {
        ops.push(Op::AddNode);
    }
}

/// A dropdown over the node keys, for a key that must be one of them.
fn node_picker(ui: &mut egui::Ui, id: &str, value: &mut String, keys: &[String]) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for key in keys {
                ui.selectable_value(value, key.clone(), key);
            }
        });
}

/// A dropdown over the node keys, or "End" for none.
fn next_picker(ui: &mut egui::Ui, id: &str, value: &mut Option<String>, keys: &[String]) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(match value.as_deref() {
            None => "End",
            Some(varif_core::BACK) => "back to the hub",
            Some(key) => key,
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "End");
            ui.selectable_value(value, Some(varif_core::BACK.to_string()), "back to the hub");
            for key in keys {
                ui.selectable_value(value, Some(key.clone()), key);
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn node_editor(
    ui: &mut egui::Ui,
    node: &mut Node,
    keys: &[String],
    sprites: &[(String, String)],
    cctx: &ConditionContext,
    state: &mut UiState,
    fallout: Fallout,
    ops: &mut Vec<Op>,
) {
    if state.rename_for != node.key {
        state.rename = node.key.clone();
        state.rename_for = node.key.clone();
    }
    ui.horizontal(|ui| {
        ui.label("Key");
        ui.text_edit_singleline(&mut state.rename);
        if ui.button("Rename").clicked() {
            ops.push(Op::Rename(node.key.clone(), state.rename.clone()));
        }
        if ui.button("Delete node").clicked() {
            ops.push(Op::AskDelete(node.key.clone()));
        }
    });
    if state.confirm_delete.as_deref() == Some(node.key.as_str()) {
        ui.group(|ui| {
            ui.label(format!(
                "Delete {}? {} links will become End, and {} entries will be removed.",
                node.key, fallout.links_ended, fallout.entries_removed
            ));
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
                    ops.push(Op::ConfirmDelete(node.key.clone()));
                }
                if ui.button("Cancel").clicked() {
                    ops.push(Op::CancelDelete);
                }
            });
        });
    }
    if !state.message.is_empty() {
        ui.colored_label(egui::Color32::YELLOW, &state.message);
    }

    ui.label("NPC says");
    ui.add(
        egui::TextEdit::multiline(&mut node.line)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    ui.horizontal(|ui| {
        ui.label("Sprite");
        key_combo(ui, "node_sprite", &mut node.sprite, sprites);
        ui.checkbox(&mut node.hub, "hub")
            .on_hover_text("Quest topics and the person's own topics are offered here too.");
    });

    ui.separator();
    ui.strong("Choices");
    let mut remove = None;
    for (index, choice) in node.choices.iter_mut().enumerate() {
        ui.push_id(("choice", index), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}.", index + 1));
                    ui.add(
                        egui::TextEdit::singleline(&mut choice.text)
                            .hint_text("what the player says"),
                    );
                    if ui.button("Remove choice").clicked() {
                        remove = Some(index);
                    }
                });
                ui.horizontal_top(|ui| {
                    ui.label("offered when");
                    ui.vertical(|ui| condition::ui(ui, "when", &mut choice.when, cctx));
                });
                actions_editor(ui, &mut choice.actions, &cctx.factions);
                ui.horizontal(|ui| {
                    ui.label("then go to");
                    next_picker(ui, "next", &mut choice.next, keys);
                });
            });
        });
    }
    if let Some(index) = remove {
        remove_choice(node, index);
    }
    if ui.button("Add choice").clicked() {
        add_choice(node);
    }
}

pub(super) fn actions_editor(
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
    factions: &[varif_core::Faction],
) {
    ui.label("Actions, in order");
    let mut remove = None;
    for (index, act) in actions.iter_mut().enumerate() {
        ui.horizontal_top(|ui| {
            if ui.small_button("Remove").clicked() {
                remove = Some(index);
            }
            ui.vertical(|ui| action::ui(ui, ("action", index), act, factions));
        });
    }
    if let Some(index) = remove {
        actions.remove(index);
    }
    if ui.small_button("Add action").clicked() {
        actions.push(action::default_of(0));
    }
}

/// The person's topics: their own, which a flag can bring and take away,
/// and, read only, those quests attach to them.
pub fn topics_ui(
    ui: &mut egui::Ui,
    file: &mut PersonFile,
    context: &EditorContext,
    quests: &[varif_core::QuestDef],
) {
    ui.heading("Topics");
    ui.label(
        "A topic is a choice offered at this person's hubs (a node marked hub, or one an \
         entry opens), without a new opening. Their own topics show while a flag is set, \
         or always when no flag is named; quests attach theirs stage by stage.",
    );
    let cctx = ConditionContext {
        sites: Vec::new(),
        factions: context.factions.clone(),
    };
    let nodes: Vec<String> = file
        .tree
        .as_ref()
        .map(|tree| tree.nodes.iter().map(|n| n.key.clone()).collect())
        .unwrap_or_default();
    let mut remove = None;
    for (index, topic) in file.topics.iter_mut().enumerate() {
        ui.push_id(("own_topic", index), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut topic.key)
                            .hint_text("key")
                            .desired_width(100.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut topic.choice.text)
                            .hint_text("what the player says"),
                    );
                    if ui.small_button("Remove").clicked() {
                        remove = Some(index);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("while flag");
                    let mut flag = topic.while_flag.clone().unwrap_or_default();
                    ui.add(
                        egui::TextEdit::singleline(&mut flag)
                            .hint_text("always")
                            .desired_width(120.0),
                    );
                    topic.while_flag = (!flag.trim().is_empty()).then_some(flag);
                    ui.checkbox(&mut topic.once, "once");
                    let mut opening = topic.at == varif_core::TopicPlace::Opening;
                    ui.checkbox(&mut opening, "as the opening");
                    topic.at = if opening {
                        varif_core::TopicPlace::Opening
                    } else if topic.at == varif_core::TopicPlace::Opening {
                        varif_core::TopicPlace::Hubs
                    } else {
                        topic.at.clone()
                    };
                    ui.label("then go to");
                    next_picker(ui, "next", &mut topic.choice.next, &nodes);
                });
                ui.horizontal_top(|ui| {
                    ui.label("offered when");
                    ui.vertical(|ui| condition::ui(ui, "when", &mut topic.choice.when, &cctx));
                });
                actions_editor(ui, &mut topic.choice.actions, &cctx.factions);
            });
        });
    }
    if let Some(index) = remove {
        file.topics.remove(index);
    }
    if ui.button("Add topic").clicked() {
        let taken: Vec<&str> = file.topics.iter().map(|t| t.key.as_str()).collect();
        let key = super::quest_doc::unique("topic", &taken);
        file.topics.push(varif_core::Topic {
            key,
            choice: Choice {
                text: String::new(),
                when: Condition::Always,
                actions: Vec::new(),
                next: None,
            },
            at: varif_core::TopicPlace::Hubs,
            once: false,
            while_flag: None,
        });
    }

    let me = file.key.as_str();
    let from_quests: Vec<String> = quests
        .iter()
        .filter_map(|quest| quest.dialogue_for(me).map(|d| (quest, d)))
        .flat_map(|(quest, dialogue)| {
            dialogue.topics.iter().map(move |topic| {
                let stages: Vec<&str> = quest
                    .stages
                    .iter()
                    .filter(|s| {
                        s.topics
                            .iter()
                            .any(|t| t.person == me && t.topic == topic.key)
                    })
                    .map(|s| s.key.as_str())
                    .collect();
                let when = if stages.is_empty() {
                    "added by an action".to_string()
                } else {
                    format!("at {}", stages.join(", "))
                };
                format!(
                    "{} / {}: \"{}\" ({when})",
                    quest.name, topic.key, topic.choice.text
                )
            })
        })
        .collect();
    if !from_quests.is_empty() {
        ui.separator();
        ui.strong("From quests (edit them in Quests mode)");
        for line in from_quests {
            ui.label(line);
        }
    }
}

#[cfg(test)]
mod tests;
