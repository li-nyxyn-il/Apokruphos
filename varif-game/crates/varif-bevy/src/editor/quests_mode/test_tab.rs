//! The Test tab: the bench that runs the quest against a world.

use super::*;

/// The test bench: a sandbox of the world with every quest as edited.
pub(super) fn test_tab(ui: &mut egui::Ui, state: &mut EditorState, index: usize, lists: &Lists) {
    let key = state.quests.quests[index].key.clone();
    ui.horizontal(|ui| {
        let label = if state.quests.bench.is_some() {
            "Reset the sandbox"
        } else {
            "Open a sandbox"
        };
        if ui.button(label).clicked() {
            match Bench::new(
                &state.main_text,
                state.factions_text.as_deref(),
                &state.disk,
                &state.quests.quests,
                &key,
            ) {
                Ok(bench) => state.quests.bench = Some(bench),
                Err(error) => state.status = format!("The sandbox does not load: {error}"),
            }
        }
        ui.weak("The sandbox uses the people files on disk and the quests as edited here.");
    });
    let mode = &mut state.quests;
    let Some(bench) = mode.bench.as_mut() else {
        return;
    };
    let quest = mode.quests[index].clone();
    ui.separator();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() * 0.5);
            bench_controls(
                ui,
                bench,
                &quest,
                &mut mode.flag,
                &mut mode.bench_person,
                lists,
            );
        });
        ui.separator();
        ui.vertical(|ui| {
            ui.strong("Log");
            egui::ScrollArea::vertical()
                .id_salt("bench_log")
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &bench.log {
                        ui.label(line);
                    }
                });
        });
    });
}

fn bench_controls(
    ui: &mut egui::Ui,
    bench: &mut Bench,
    quest: &QuestDef,
    flag: &mut String,
    person: &mut String,
    lists: &Lists,
) {
    let key = quest.key.clone();
    match bench.world.quest_state(&key).cloned() {
        None => {
            ui.label("Not started.");
            if ui.button("Start the quest").clicked() {
                bench.run(Command::StartQuest { quest: key.clone() });
            }
        }
        Some(qs) => {
            let seen = if qs.known { "" } else { ", unseen" };
            match &qs.outcome {
                Some(outcome) => {
                    ui.label(format!("Ended: {} at {}{seen}", outcome.name(), qs.stage))
                }
                None => ui.label(format!(
                    "At {} for {} min (quest {} min){seen}",
                    qs.stage, qs.stage_minutes, qs.quest_minutes
                )),
            };
            let path: Vec<&str> = qs.path.iter().map(|(s, _)| s.as_str()).collect();
            ui.weak(format!("Path: {}", path.join(" > ")));
            if qs.outcome.is_none() {
                if let Some(stage) = quest.stage(&qs.stage) {
                    for objective in &stage.objectives {
                        let done = qs.objectives.contains(&objective.key);
                        ui.horizontal(|ui| {
                            ui.label(if done { "[x]" } else { "[ ]" });
                            ui.label(if objective.text.is_empty() {
                                &objective.key
                            } else {
                                &objective.text
                            });
                            if !done && ui.small_button("Complete").clicked() {
                                let result = bench.world.complete_objective(&key, &objective.key);
                                bench.result(result);
                            }
                        });
                    }
                    for (i, exit) in stage.exits.iter().enumerate() {
                        if ui
                            .button(format!(
                                "Take way out {}: {} to {}",
                                i + 1,
                                exit.trigger.name(),
                                exit.to
                            ))
                            .clicked()
                        {
                            let result = bench.world.take_exit(&key, i);
                            bench.result(result);
                        }
                    }
                }
                if quest.kind == QuestKind::Side && ui.button("Abandon").clicked() {
                    bench.run(Command::AbandonQuest { quest: key.clone() });
                }
            }
            ui.horizontal(|ui| {
                ui.label("Jump to stage");
                for stage in &quest.stages {
                    if ui.small_button(&stage.key).clicked() {
                        bench.run(Command::SetQuestStage {
                            quest: key.clone(),
                            stage: stage.key.clone(),
                        });
                    }
                }
            });
        }
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(flag)
                .hint_text("flag")
                .desired_width(120.0),
        );
        if ui.button("Set").clicked() {
            bench.set_flag(flag, true);
        }
        if ui.button("Clear").clicked() {
            bench.set_flag(flag, false);
        }
    });
    ui.horizontal(|ui| {
        for (label, minutes) in [
            ("+1 hour", 60),
            ("+1 day", 24 * 60),
            ("+1 week", 7 * 24 * 60),
        ] {
            if ui.button(label).clicked() {
                let moved = bench.world.advance(minutes, AdvanceKind::Pass);
                bench.log.push(format!("{label}."));
                bench.result(Ok(moved.events));
            }
        }
    });
    ui.horizontal(|ui| {
        key_pick(ui, "bench_person", person, &lists.people, "one");
        let id = bench.world.person_by_key(person);
        ui.add_enabled_ui(id.is_some(), |ui| {
            if ui.button("Talk").clicked() {
                bench.talk_to(person);
            }
            if let Some(id) = id {
                if ui.button("Kill").clicked() {
                    bench.run(Command::Kill {
                        person: id,
                        by: bench.world.player_id(),
                    });
                }
                if ui.button("Attack").clicked() {
                    bench.run(Command::Attack {
                        person: id,
                        by: bench.world.player_id(),
                    });
                }
            }
        });
    });
    if let Some(id) = bench.world.conversation {
        ui.group(|ui| {
            if let Some(line) = bench.world.npc_line() {
                ui.label(format!("\"{line}\""));
            }
            let options = bench.world.dialogue_options(id);
            let mut said = None;
            for (i, option) in options.iter().enumerate() {
                if ui.button(format!("{}. {}", i + 1, option.text)).clicked() {
                    said = Some(i);
                }
            }
            if ui.button("Leave").clicked() {
                bench.run(Command::EndConversation);
            }
            if let Some(line) = said {
                bench.run(Command::Say { line });
            }
        });
    }
}
