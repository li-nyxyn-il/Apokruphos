//! The Dialogue tab: the quest's topics and nodes.

use super::*;

/// A change to the quest's dialogue, made after drawing.
enum DialogueOp {
    AddPerson(String),
    RemovePerson(usize),
    AddTopic(usize),
    AddNode(usize),
    RemoveNode(usize, String),
    SelectNode(Option<String>),
}

pub(super) fn dialogue_tab(
    ui: &mut egui::Ui,
    quest: &mut QuestDef,
    mode: &mut QuestsMode,
    lists: &Lists,
) {
    ui.label(
        "What this quest adds to conversations. A topic is a choice a stage attaches to \
         a person; it leads into the quest's own nodes, and a choice going to <back> \
         returns to where the topic was chosen.",
    );
    let mut ops = Vec::new();
    ui.horizontal(|ui| {
        for (i, dialogue) in quest.dialogue.iter().enumerate() {
            let name = lists
                .people
                .iter()
                .find(|(k, _)| *k == dialogue.person)
                .map_or(dialogue.person.clone(), |(_, n)| n.clone());
            if ui.selectable_label(mode.person == Some(i), name).clicked() {
                mode.person = Some(i);
                mode.node = None;
            }
        }
        let taken: Vec<&str> = quest.dialogue.iter().map(|d| d.person.as_str()).collect();
        let free: Vec<(String, String)> = lists
            .people
            .iter()
            .filter(|(k, _)| !taken.contains(&k.as_str()))
            .cloned()
            .collect();
        key_pick(ui, "new_person", &mut mode.new_person, &free, "one");
        if ui
            .add_enabled(!mode.new_person.is_empty(), egui::Button::new("Add person"))
            .clicked()
        {
            ops.push(DialogueOp::AddPerson(std::mem::take(&mut mode.new_person)));
        }
    });
    if mode.person.is_some_and(|i| i >= quest.dialogue.len()) {
        mode.person = None;
    }
    let Some(at) = mode.person else {
        ui.weak("Pick a person, or add one.");
        apply_dialogue_ops(ops, quest, mode);
        return;
    };
    ui.separator();
    let quest_key = quest.key.clone();
    let dialogue = &mut quest.dialogue[at];
    let nodes: Vec<String> = dialogue.nodes.iter().map(|n| n.key.clone()).collect();

    ui.horizontal(|ui| {
        ui.heading(format!("Topics for {}", dialogue.person));
        if ui.small_button("Add topic").clicked() {
            ops.push(DialogueOp::AddTopic(at));
        }
        if ui.small_button("Remove this person").clicked() {
            ops.push(DialogueOp::RemovePerson(at));
        }
    });
    let mut remove_topic = None;
    for (i, topic) in dialogue.topics.iter_mut().enumerate() {
        ui.push_id(("topic", i), |ui| {
            ui.group(|ui| {
                topic_editor(ui, topic, &nodes, &quest_key, lists);
                if ui.small_button("Remove topic").clicked() {
                    remove_topic = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove_topic {
        dialogue.topics.remove(i);
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.heading("Nodes");
        if ui.small_button("Add node").clicked() {
            ops.push(DialogueOp::AddNode(at));
        }
    });
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(160.0);
            for key in &nodes {
                if ui
                    .selectable_label(mode.node.as_ref() == Some(key), key)
                    .clicked()
                {
                    ops.push(DialogueOp::SelectNode(Some(key.clone())));
                }
            }
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(index) = mode
                .node
                .as_ref()
                .and_then(|k| dialogue.nodes.iter().position(|n| n.key == *k))
            else {
                ui.weak("Pick a node.");
                return;
            };
            let node = &mut dialogue.nodes[index];
            ui.push_id(("node", index), |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} (from elsewhere: {quest_key}/{})",
                        node.key, node.key
                    ));
                    if ui.small_button("Delete node").clicked() {
                        ops.push(DialogueOp::RemoveNode(at, node.key.clone()));
                    }
                });
                node_editor(ui, node, &nodes, lists);
            });
        });
    });
    apply_dialogue_ops(ops, quest, mode);
}

fn apply_dialogue_ops(ops: Vec<DialogueOp>, quest: &mut QuestDef, mode: &mut QuestsMode) {
    for op in ops {
        match op {
            DialogueOp::AddPerson(person) => {
                quest.dialogue.push(QuestDialogue {
                    person,
                    topics: Vec::new(),
                    nodes: Vec::new(),
                });
                mode.person = Some(quest.dialogue.len() - 1);
                mode.node = None;
            }
            DialogueOp::RemovePerson(at) => {
                let person = quest.dialogue.remove(at).person;
                for stage in &mut quest.stages {
                    stage.topics.retain(|t| t.person != person);
                }
                mode.person = None;
            }
            DialogueOp::AddTopic(at) => {
                let node_count = quest.dialogue[at].nodes.len();
                quest_doc::add_topic(&mut quest.dialogue[at]);
                if let Some(node) = quest.dialogue[at].nodes.get(node_count) {
                    mode.node = Some(node.key.clone());
                }
            }
            DialogueOp::AddNode(at) => {
                mode.node = Some(quest_doc::add_node(&mut quest.dialogue[at]));
            }
            DialogueOp::RemoveNode(at, key) => {
                let dialogue = &mut quest.dialogue[at];
                dialogue.nodes.retain(|n| n.key != key);
                let gone = Some(key.clone());
                for choice in dialogue
                    .topics
                    .iter_mut()
                    .map(|t| &mut t.choice)
                    .chain(dialogue.nodes.iter_mut().flat_map(|n| n.choices.iter_mut()))
                {
                    if choice.next == gone {
                        choice.next = None;
                    }
                }
                mode.node = None;
            }
            DialogueOp::SelectNode(key) => mode.node = key,
        }
    }
}

fn topic_editor(
    ui: &mut egui::Ui,
    topic: &mut Topic,
    nodes: &[String],
    quest_key: &str,
    lists: &Lists,
) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut topic.key)
                .hint_text("key")
                .desired_width(100.0),
        );
        ui.weak(format!("({quest_key}/{})", topic.key));
        ui.add(
            egui::TextEdit::singleline(&mut topic.choice.text).hint_text("what the player says"),
        );
    });
    ui.horizontal(|ui| {
        ui.label("offered");
        let mut index = match topic.at {
            TopicPlace::Hubs => 0,
            TopicPlace::Node(_) => 1,
            TopicPlace::Opening => 2,
        };
        let before = index;
        egui::ComboBox::from_id_salt("at")
            .selected_text(["at every hub", "at one node", "as the opening"][index])
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut index, 0, "at every hub");
                ui.selectable_value(&mut index, 1, "at one node");
                ui.selectable_value(&mut index, 2, "as the opening");
            });
        if index != before {
            topic.at = match index {
                1 => TopicPlace::Node(String::new()),
                2 => TopicPlace::Opening,
                _ => TopicPlace::Hubs,
            };
        }
        if let TopicPlace::Node(node) = &mut topic.at {
            ui.add(
                egui::TextEdit::singleline(node)
                    .hint_text("a node of the person's tree")
                    .desired_width(140.0),
            );
        }
        ui.checkbox(&mut topic.once, "once");
        ui.label("then go to");
        next_pick(ui, "next", &mut topic.choice.next, nodes);
    });
    ui.horizontal_top(|ui| {
        ui.label("offered when");
        ui.vertical(|ui| condition::ui(ui, "when", &mut topic.choice.when, &lists.conditions));
    });
    actions_editor(ui, &mut topic.choice.actions, &lists.conditions.factions);
}

/// A drop-down over where a choice goes: End, back to the hub, or a node of
/// this quest's dialogue.
fn next_pick(ui: &mut egui::Ui, id: &str, value: &mut Option<String>, nodes: &[String]) {
    let shown = match value.as_deref() {
        None => "End".to_string(),
        Some(BACK) => "back to the hub".to_string(),
        Some(key) => key.to_string(),
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "End");
            ui.selectable_value(value, Some(BACK.to_string()), "back to the hub");
            for key in nodes {
                ui.selectable_value(value, Some(key.clone()), key);
            }
        });
}

fn node_editor(ui: &mut egui::Ui, node: &mut Node, nodes: &[String], lists: &Lists) {
    ui.label("NPC says");
    ui.add(
        egui::TextEdit::multiline(&mut node.line)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    ui.checkbox(&mut node.hub, "hub: offers the person's topics here too");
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
                    if ui.small_button("Remove").clicked() {
                        remove = Some(index);
                    }
                });
                ui.horizontal_top(|ui| {
                    ui.label("offered when");
                    ui.vertical(|ui| {
                        condition::ui(ui, "when", &mut choice.when, &lists.conditions)
                    });
                });
                actions_editor(ui, &mut choice.actions, &lists.conditions.factions);
                ui.horizontal(|ui| {
                    ui.label("then go to");
                    next_pick(ui, "next", &mut choice.next, nodes);
                });
            });
        });
    }
    if let Some(index) = remove {
        node.choices.remove(index);
    }
    if ui.button("Add choice").clicked() {
        node.choices.push(Choice {
            text: String::new(),
            when: Condition::Always,
            actions: Vec::new(),
            next: Some(BACK.to_string()),
        });
    }
}
