//! The Stages tab: each stage, its objective, exits and conditions.

use super::*;

pub(super) fn stage_pick(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut String,
    stages: &[String],
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for key in stages {
                ui.selectable_value(value, key.clone(), key);
            }
        });
}

/// What the player could spend an evening on.
fn deeds_editor(
    ui: &mut egui::Ui,
    deeds: &mut Vec<varif_core::NightDeed>,
    conditions: &ConditionContext,
) {
    let mut remove = None;
    for (i, deed) in deeds.iter_mut().enumerate() {
        ui.push_id(("evening", i), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut deed.key)
                            .hint_text("the signal it fires")
                            .desired_width(100.0),
                    );
                    ui.add(egui::TextEdit::singleline(&mut deed.label).hint_text("the choice"));
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut deed.says)
                        .hint_text("what the player is told")
                        .desired_rows(2),
                );
                ui.horizontal_top(|ui| {
                    ui.label("only when");
                    ui.vertical(|ui| condition::ui(ui, "when", &mut deed.when, conditions));
                });
            });
        });
    }
    if let Some(i) = remove {
        deeds.remove(i);
    }
    if ui.button("Add a deed").clicked() {
        let taken: Vec<&str> = deeds.iter().map(|deed| deed.key.as_str()).collect();
        let key = quest_doc::unique("deed", &taken);
        deeds.push(varif_core::NightDeed {
            key,
            label: String::new(),
            when: Condition::Always,
            says: String::new(),
        });
    }
}

/// A list of people, by key, with a way to add and remove each.
fn people_list(ui: &mut egui::Ui, id: &str, list: &mut Vec<String>, people: &[(String, String)]) {
    let mut remove = None;
    for (i, key) in list.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(key);
            if ui.small_button("Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
    }
    let mut added = None;
    key_combo(ui, ("people-list", id), &mut added, people);
    if let Some(key) = added.filter(|key| !list.contains(key)) {
        list.push(key);
    }
}

/// A change to the list of stages, made after drawing.
enum StageOp {
    Select(String),
    Add,
    Rename(String, String),
    Delete(String),
}

pub(super) fn stages_tab(
    ui: &mut egui::Ui,
    quest: &mut QuestDef,
    mode: &mut QuestsMode,
    tctx: &TriggerContext,
    lists: &Lists,
) {
    let keys: Vec<String> = quest.stages.iter().map(|s| s.key.clone()).collect();
    if mode.stage.as_ref().is_none_or(|k| !keys.contains(k)) {
        mode.stage = keys.first().cloned();
    }
    let unreachable = quest.unreachable_stages();
    let mut ops = Vec::new();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(180.0);
            if ui.button("Add stage").clicked() {
                ops.push(StageOp::Add);
            }
            for key in &keys {
                let stage = quest.stage(key).expect("listed");
                let mut label = key.clone();
                if *key == quest.first {
                    label = format!("> {label}");
                }
                if let Some(outcome) = &stage.ending {
                    label.push_str(&format!(" [{}]", outcome.name()));
                }
                if unreachable.contains(key) {
                    label.push_str(" (unreached)");
                }
                if ui
                    .selectable_label(mode.stage.as_ref() == Some(key), label)
                    .clicked()
                {
                    ops.push(StageOp::Select(key.clone()));
                }
            }
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(at) = mode
                .stage
                .as_ref()
                .and_then(|k| quest.stages.iter().position(|s| s.key == *k))
            else {
                ui.weak("Add a stage.");
                return;
            };
            let quest_key = quest.key.clone();
            let topics: Vec<(String, String)> = quest
                .dialogue
                .iter()
                .flat_map(|d| {
                    d.topics
                        .iter()
                        .map(move |t| (d.person.clone(), t.key.clone()))
                })
                .collect();
            ui.push_id(("stage", at), |ui| {
                stage_editor(
                    ui, quest, at, &keys, &topics, &quest_key, mode, tctx, lists, &mut ops,
                );
            });
        });
    });
    for op in ops {
        match op {
            StageOp::Select(key) => mode.stage = Some(key),
            StageOp::Add => {
                let key = quest_doc::add_stage(quest, "stage");
                mode.stage = Some(key);
            }
            StageOp::Rename(old, new) => match quest_doc::rename_stage(quest, &old, &new) {
                Ok(()) => mode.stage = Some(new.trim().to_string()),
                Err(message) => mode.warnings.insert(0, message),
            },
            StageOp::Delete(key) => match quest_doc::delete_stage(quest, &key) {
                Ok(_) => mode.stage = None,
                Err(message) => mode.warnings.insert(0, message),
            },
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stage_editor(
    ui: &mut egui::Ui,
    quest: &mut QuestDef,
    at: usize,
    keys: &[String],
    topics: &[(String, String)],
    quest_key: &str,
    mode: &mut QuestsMode,
    tctx: &TriggerContext,
    lists: &Lists,
    ops: &mut Vec<StageOp>,
) {
    let stage = &mut quest.stages[at];
    if mode.stage_rename.is_empty() || !keys.contains(&mode.stage_rename) {
        mode.stage_rename = stage.key.clone();
    }
    ui.horizontal(|ui| {
        ui.label("Key");
        ui.text_edit_singleline(&mut mode.stage_rename);
        if ui.button("Rename").clicked() {
            ops.push(StageOp::Rename(
                stage.key.clone(),
                mode.stage_rename.clone(),
            ));
        }
        if ui.button("Delete stage").clicked() {
            ops.push(StageOp::Delete(stage.key.clone()));
        }
    });
    ui.label("Journal line on entering");
    ui.add(
        egui::TextEdit::multiline(&mut stage.journal)
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    ui.horizontal(|ui| {
        ui.label("Objective");
        ui.add(
            egui::TextEdit::singleline(&mut stage.objective)
                .hint_text("what the log shows as the current goal")
                .desired_width(f32::INFINITY),
        );
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut stage.reveal, "reveals an unseen quest");
        ui.label("Ending");
        outcome_editor(ui, &mut stage.ending);
    });
    if stage.ending.is_some() && !stage.exits.is_empty() {
        ui.colored_label(
            egui::Color32::YELLOW,
            "An ending has no ways out; its exits are never tried.",
        );
    }

    ui.separator();
    ui.collapsing("On entering, run", |ui| {
        actions_editor(ui, &mut stage.on_enter, &lists.conditions.factions);
    });

    ui.collapsing(
        format!("Topics attached at this stage ({})", stage.topics.len()),
        |ui| {
            let mut remove = None;
            for (i, topic) in stage.topics.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let current = format!("{} / {}", topic.person, topic.topic);
                    egui::ComboBox::from_id_salt(("topic", i))
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (person, key) in topics {
                                let chosen = topic.person == *person && topic.topic == *key;
                                if ui
                                    .selectable_label(chosen, format!("{person} / {key}"))
                                    .clicked()
                                {
                                    *topic = TopicRef {
                                        person: person.clone(),
                                        topic: key.clone(),
                                    };
                                }
                            }
                        });
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                stage.topics.remove(i);
            }
            if topics.is_empty() {
                ui.weak("This quest has no topics yet; add them in the Dialogue tab.");
            } else if ui.small_button("Attach a topic").clicked() {
                let (person, topic) = topics[0].clone();
                stage.topics.push(TopicRef { person, topic });
            }
        },
    );

    ui.collapsing(
        format!(
            "If somebody dies ({} needed, {} not)",
            stage.needs.len(),
            stage.without.len()
        ),
        |ui| {
            ui.label("Cannot go on without: the quest closes when one of them is dead.");
            people_list(ui, "needs", &mut stage.needs, &lists.people);
            ui.label("Named here, but can go on without:");
            people_list(ui, "without", &mut stage.without, &lists.people);
        },
    );

    ui.collapsing(format!("In an evening ({})", stage.evening.len()), |ui| {
        deeds_editor(ui, &mut stage.evening, &lists.conditions)
    });

    ui.separator();
    ui.strong("Objectives, in any order");
    let mut remove = None;
    for (i, objective) in stage.objectives.iter_mut().enumerate() {
        ui.push_id(("objective", i), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut objective.key)
                            .hint_text("key")
                            .desired_width(100.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut objective.text)
                            .hint_text("what the log shows"),
                    );
                    ui.checkbox(&mut objective.optional, "optional");
                    ui.checkbox(&mut objective.hidden, "hidden until done");
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                trigger::ui(ui, "trigger", &mut objective.trigger, tctx);
                ui.horizontal_top(|ui| {
                    ui.label("and when");
                    ui.vertical(|ui| {
                        condition::ui(ui, "when", &mut objective.when, &lists.conditions)
                    });
                });
                actions_editor(ui, &mut objective.actions, &lists.conditions.factions);
            });
        });
    }
    if let Some(i) = remove {
        stage.objectives.remove(i);
    }
    if ui.button("Add objective").clicked() {
        let taken: Vec<&str> = stage.objectives.iter().map(|o| o.key.as_str()).collect();
        let key = quest_doc::unique("objective", &taken);
        stage.objectives.push(Objective {
            key,
            text: String::new(),
            trigger: Trigger::Manual,
            when: Condition::Always,
            actions: Vec::new(),
            optional: false,
            hidden: false,
        });
    }

    ui.separator();
    ui.strong("Ways out, tried in order; the first to fire wins");
    let mut remove = None;
    let mut shift = None;
    let count = stage.exits.len();
    for (i, exit) in stage.exits.iter_mut().enumerate() {
        ui.push_id(("exit", i), |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}. go to", i + 1));
                    stage_pick(ui, "to", &mut exit.to, keys);
                    if ui
                        .add_enabled(i > 0, egui::Button::new("Up").small())
                        .clicked()
                    {
                        shift = Some((i, -1));
                    }
                    if ui
                        .add_enabled(i + 1 < count, egui::Button::new("Down").small())
                        .clicked()
                    {
                        shift = Some((i, 1));
                    }
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                trigger::ui(ui, "trigger", &mut exit.trigger, tctx);
                ui.horizontal_top(|ui| {
                    ui.label("and when");
                    ui.vertical(|ui| condition::ui(ui, "when", &mut exit.when, &lists.conditions));
                });
                actions_editor(ui, &mut exit.actions, &lists.conditions.factions);
            });
        });
    }
    if let Some((i, by)) = shift {
        quest_doc::move_in(&mut stage.exits, i, by);
    }
    if let Some(i) = remove {
        stage.exits.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.button("Add way out").clicked() {
            let to = keys
                .iter()
                .find(|k| **k != stage.key)
                .cloned()
                .unwrap_or_else(|| stage.key.clone());
            stage.ending = None;
            stage.exits.push(Transition {
                trigger: Trigger::Manual,
                when: Condition::Always,
                actions: Vec::new(),
                to,
            });
        }
        ui.weak(format!(
            "A choice can move this quest with Signal {{ quest: \"{quest_key}\", .. }}."
        ));
    });
}
