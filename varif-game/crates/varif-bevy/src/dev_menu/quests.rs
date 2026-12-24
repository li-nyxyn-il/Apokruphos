//! DEBUG: the dev menu's quests tab, with the fireside talks.

use bevy::prelude::*;
use bevy_egui::egui;
use varif_core::{Command, DebugCommand, World};

pub(super) fn quests_tab(ui: &mut egui::Ui, world: &World, out: &mut Vec<Command>) {
    if world.quests.is_empty() {
        ui.label("This world has no quests.");
    }
    for quest in &world.quests {
        let state = world.quest_state(&quest.key);
        let status = match state {
            None => "not started".to_string(),
            Some(s) if s.is_over() => format!("over, at {}", s.stage),
            Some(s) => format!("at {}", s.stage),
        };
        egui::CollapsingHeader::new(format!("{} - {status}", quest.name))
            .id_salt(("dev_quest", &quest.key))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if state.is_none() && ui.button("Start").clicked() {
                        out.push(Command::StartQuest {
                            quest: quest.key.clone(),
                        });
                    }
                    if state.is_some_and(|s| !s.is_over()) && ui.button("Abandon").clicked() {
                        out.push(Command::AbandonQuest {
                            quest: quest.key.clone(),
                        });
                    }
                });
                ui.label("Jump to stage:");
                ui.horizontal_wrapped(|ui| {
                    for stage in &quest.stages {
                        let here = state.is_some_and(|s| s.stage == stage.key);
                        if ui.selectable_label(here, &stage.key).clicked() {
                            out.push(Command::SetQuestStage {
                                quest: quest.key.clone(),
                                stage: stage.key.clone(),
                            });
                        }
                    }
                });
            });
    }
    ui.separator();
    ui.strong("Fireside talks");
    if ui.button("Forget which were told").clicked() {
        out.push(Command::Debug(DebugCommand::ForgetTalks));
    }
    for talk in &world.talks().talks {
        ui.horizontal(|ui| {
            if ui.button("Tell").clicked() {
                out.push(Command::Debug(DebugCommand::OpenTalk {
                    talk: talk.key.clone(),
                }));
            }
            let state = if world.talks_told.contains(&talk.key) {
                "told"
            } else if world.talk_is_ready(talk) {
                "could be told now"
            } else {
                "waits"
            };
            ui.label(format!("{} - {state}", talk.key));
        });
    }
}
