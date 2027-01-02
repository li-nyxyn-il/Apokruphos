//! The Apokruphos desktop launcher hub UI.

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea,
    Stroke, TextureHandle, TextureOptions, Vec2,
};

use crate::config::{BuildProfile, GameView, LauncherSettings, SETTINGS_FILE};
use crate::palette::{
    apply_theme, decode_icon, ANTIQUE_BRONZE, BLUE_MID, BLUE_SHADE, BRONZE_DARK, CHARCOAL,
    CLIFF_TEAL, CLOAK_BRIGHT, CLOAK_MID, HEARTH_DARK, HIGHLIGHT_GOLD, IVORY, LACE_BLACK,
    ORNAMENT_GOLD, PALE_SILVER, SILVER_MID, STAR_GOLD, VALLEY_GREEN, VOID_INK, WARM_BLACK,
};
use crate::runner::{JobStatus, LineKind, ProcessManager};
use crate::workspace::{
    cli_tool_spec, discover_workspace, editor_spec, game_spec, interactive_cli_terminal_spec,
    CliTool, WorkspaceMode,
};

/// State for the Apokruphos Launcher window.
pub struct LauncherApp {
    workspace: WorkspaceMode,
    settings_path: PathBuf,
    settings: LauncherSettings,
    runner: ProcessManager,
    custom_cli_args: String,
    auto_scroll: bool,
    emblem: Option<TextureHandle>,
}

impl LauncherApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_theme(&cc.egui_ctx);

        let workspace = discover_workspace();
        let settings_path = workspace.root().join(SETTINGS_FILE);
        let settings = LauncherSettings::load(&settings_path);

        let emblem = decode_icon().ok().map(|(rgba, width, height)| {
            let image =
                ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
            cc.egui_ctx
                .load_texture("apokruphos_emblem", image, TextureOptions::LINEAR)
        });

        let mut runner = ProcessManager::default();
        let mode_note = match &workspace {
            WorkspaceMode::CargoWorkspace(dir) => {
                format!("Workspace ready at {}", dir.display())
            }
            WorkspaceMode::Standalone(dir) => {
                format!("Standalone mode in {}", dir.display())
            }
        };
        runner.push_note("Hub", LineKind::Info, mode_note);

        Self {
            workspace,
            settings_path,
            settings,
            runner,
            custom_cli_args: String::new(),
            auto_scroll: true,
            emblem,
        }
    }

    fn save_settings(&mut self) {
        if let Err(error) = self.settings.save(&self.settings_path) {
            self.runner.push_note("Hub", LineKind::Error, error);
        }
    }

    fn launch_game(&mut self, ctx: &egui::Context) {
        let spec = game_spec(&self.workspace, &self.settings);
        self.runner.spawn(&spec, Some(ctx.clone()));
    }

    fn launch_editor(&mut self, ctx: &egui::Context) {
        let spec = editor_spec(&self.workspace, &self.settings);
        self.runner.spawn(&spec, Some(ctx.clone()));
    }

    fn launch_cli_terminal(&mut self, ctx: &egui::Context) {
        match interactive_cli_terminal_spec(&self.workspace, &self.settings) {
            Ok(spec) => self.runner.spawn(&spec, Some(ctx.clone())),
            Err(error) => self.runner.push_note("CLI", LineKind::Error, error),
        }
    }

    fn run_cli_tool(&mut self, ctx: &egui::Context, tool: CliTool) {
        match cli_tool_spec(&self.workspace, &self.settings, &tool) {
            Ok(spec) => self.runner.spawn(&spec, Some(ctx.clone())),
            Err(error) => self.runner.push_note("CLI Tool", LineKind::Error, error),
        }
    }

    fn draw_header(&self, ui: &mut egui::Ui) {
        let running = self.runner.running_count();
        Frame::new()
            .fill(WARM_BLACK)
            .stroke(Stroke::new(1.0, BRONZE_DARK))
            .inner_margin(Margin::symmetric(18, 12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(emblem) = &self.emblem {
                        ui.add(
                            egui::Image::new(emblem)
                                .fit_to_exact_size(Vec2::splat(44.0))
                                .corner_radius(CornerRadius::same(8)),
                        );
                        ui.add_space(6.0);
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("APOKRUPHOS")
                                .size(22.0)
                                .strong()
                                .color(STAR_GOLD),
                        );
                        ui.label(
                            RichText::new("Game, Editor & Command-Line Hub")
                                .size(12.5)
                                .color(ORNAMENT_GOLD),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (badge_fill, badge_stroke, badge_text) = if running > 0 {
                            (CLIFF_TEAL, BLUE_MID, format!("{running} running"))
                        } else {
                            (LACE_BLACK, BRONZE_DARK, "Idle".to_string())
                        };
                        Frame::new()
                            .fill(badge_fill)
                            .stroke(Stroke::new(1.0, badge_stroke))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.label(RichText::new(badge_text).size(12.0).color(IVORY));
                            });

                        ui.add_space(8.0);
                        let root_text = self.workspace.root().display().to_string();
                        ui.label(RichText::new(root_text).size(11.5).color(PALE_SILVER))
                            .on_hover_text("Detected Apokruphos workspace directory");
                    });
                });
            });
    }

    fn draw_launch_cards(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut settings_changed = false;
        let spacing = 12.0;
        let avail = ui.available_width();
        let card_width = ((avail - spacing * 2.0) / 3.0).max(200.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;

            // 1. Play Game card
            ui.allocate_ui_with_layout(
                Vec2::new(card_width, 168.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    card_frame(STAR_GOLD).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(card_width - 28.0, 140.0));
                        ui.label(
                            RichText::new("Play Game")
                                .size(17.0)
                                .strong()
                                .color(HIGHLIGHT_GOLD),
                        );
                        ui.label(
                            RichText::new(
                                "Launch the playable Bevy world in 3D Pixel Vista or legacy 2D view.",
                            )
                            .size(12.0)
                            .color(PALE_SILVER),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("View:").size(12.0).color(ORNAMENT_GOLD));
                            if ui
                                .selectable_value(
                                    &mut self.settings.game_view,
                                    GameView::ThreeD,
                                    "3D",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                            if ui
                                .selectable_value(
                                    &mut self.settings.game_view,
                                    GameView::TwoD,
                                    "2D",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                        });
                        ui.add_space(8.0);
                        let btn = egui::Button::new(
                            RichText::new("Launch Game")
                                .size(14.0)
                                .strong()
                                .color(VOID_INK),
                        )
                        .fill(STAR_GOLD)
                        .stroke(Stroke::new(1.0, HIGHLIGHT_GOLD))
                        .min_size(Vec2::new(ui.available_width(), 34.0));
                        let (workspace, settings) = (&self.workspace, &self.settings);
                        let tip = |ui: &mut egui::Ui| {
                            ui.label(game_spec(workspace, settings).display_command());
                        };
                        if ui.add(btn).on_hover_ui(tip).clicked() {
                            self.launch_game(ctx);
                        }
                    });
                },
            );

            // 2. Editor card
            ui.allocate_ui_with_layout(
                Vec2::new(card_width, 168.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    card_frame(ANTIQUE_BRONZE).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(card_width - 28.0, 140.0));
                        ui.label(
                            RichText::new("World & NPC Editor")
                                .size(17.0)
                                .strong()
                                .color(HIGHLIGHT_GOLD),
                        );
                        ui.label(
                            RichText::new(
                                "Author people, factions, quests, towns, roads, and sculpted terrain.",
                            )
                            .size(12.0)
                            .color(PALE_SILVER),
                        );
                        ui.add_space(32.0);
                        let btn = egui::Button::new(
                            RichText::new("Open Editor")
                                .size(14.0)
                                .strong()
                                .color(IVORY),
                        )
                        .fill(ANTIQUE_BRONZE)
                        .stroke(Stroke::new(1.0, ORNAMENT_GOLD))
                        .min_size(Vec2::new(ui.available_width(), 34.0));
                        let (workspace, settings) = (&self.workspace, &self.settings);
                        let tip = |ui: &mut egui::Ui| {
                            ui.label(editor_spec(workspace, settings).display_command());
                        };
                        if ui.add(btn).on_hover_ui(tip).clicked() {
                            self.launch_editor(ctx);
                        }
                    });
                },
            );

            // 3. Interactive CLI card
            ui.allocate_ui_with_layout(
                Vec2::new(card_width, 168.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    card_frame(BLUE_SHADE).show(ui, |ui| {
                        ui.set_min_size(Vec2::new(card_width - 28.0, 140.0));
                        ui.label(
                            RichText::new("Command-Line Rules")
                                .size(17.0)
                                .strong()
                                .color(HIGHLIGHT_GOLD),
                        );
                        ui.label(
                            RichText::new(
                                "Open an interactive terminal running `varif-cli` to walk the road & test rules.",
                            )
                            .size(12.0)
                            .color(PALE_SILVER),
                        );
                        ui.add_space(32.0);
                        let btn = egui::Button::new(
                            RichText::new("Launch CLI Terminal")
                                .size(14.0)
                                .strong()
                                .color(IVORY),
                        )
                        .fill(CLIFF_TEAL)
                        .stroke(Stroke::new(1.0, BLUE_MID))
                        .min_size(Vec2::new(ui.available_width(), 34.0));
                        let (workspace, settings) = (&self.workspace, &self.settings);
                        let tip = |ui: &mut egui::Ui| {
                            let spec =
                                crate::workspace::interactive_cli_inner_spec(workspace, settings);
                            ui.label(spec.display_command());
                        };
                        if ui.add(btn).on_hover_ui(tip).clicked() {
                            self.launch_cli_terminal(ctx);
                        }
                    });
                },
            );
        });

        if settings_changed {
            self.save_settings();
        }
    }

    fn draw_settings_strip(&mut self, ui: &mut egui::Ui) {
        let mut settings_changed = false;
        Frame::new()
            .fill(WARM_BLACK)
            .stroke(Stroke::new(1.0, BRONZE_DARK))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Build Profile:")
                            .strong()
                            .color(ORNAMENT_GOLD),
                    );
                    if self.workspace.is_workspace() {
                        if ui
                            .selectable_value(
                                &mut self.settings.profile,
                                BuildProfile::Debug,
                                "Debug",
                            )
                            .changed()
                        {
                            settings_changed = true;
                        }
                        if ui
                            .selectable_value(
                                &mut self.settings.profile,
                                BuildProfile::Release,
                                "Release",
                            )
                            .changed()
                        {
                            settings_changed = true;
                        }
                    } else {
                        ui.label(RichText::new("Standalone binaries").color(PALE_SILVER));
                    }

                    ui.separator();

                    ui.label(RichText::new("Data Folder:").strong().color(ORNAMENT_GOLD));
                    let edit = egui::TextEdit::singleline(&mut self.settings.data_dir)
                        .desired_width(180.0)
                        .hint_text("data");
                    // Saved once typing is done, not on every key.
                    if ui.add(edit).lost_focus() {
                        settings_changed = true;
                    }
                    if ui.small_button("Reset").clicked() && self.settings.data_dir != "data" {
                        self.settings.data_dir = "data".to_string();
                        settings_changed = true;
                    }

                    let exists = self.workspace.world_exists(&self.settings);
                    let (status_color, status_text) = if exists {
                        (
                            VALLEY_GREEN,
                            format!("Found {}", self.settings.world_path().display()),
                        )
                    } else {
                        (
                            CLOAK_MID,
                            format!("Missing {}", self.settings.world_path().display()),
                        )
                    };
                    ui.label(RichText::new(status_text).size(12.0).color(status_color));
                });
            });

        if settings_changed {
            self.save_settings();
        }
    }

    fn draw_cli_tools(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut settings_changed = false;
        Frame::new()
            .fill(WARM_BLACK)
            .stroke(Stroke::new(1.0, BRONZE_DARK))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("CLI Tools")
                        .size(14.5)
                        .strong()
                        .color(STAR_GOLD),
                );
                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Check Data (--strict)")
                        .on_hover_text("Validate world, people, quests, maps, and assets")
                        .clicked()
                    {
                        self.run_cli_tool(ctx, CliTool::CheckDataStrict);
                    }
                    if ui
                        .button("Town Ground")
                        .on_hover_text("Refresh towns' copies of ground heights")
                        .clicked()
                    {
                        self.run_cli_tool(ctx, CliTool::TownGround);
                    }
                    if ui
                        .button("Survey Water")
                        .on_hover_text(
                            "Regenerate streams.bin from the height map (best in Release)",
                        )
                        .clicked()
                    {
                        self.run_cli_tool(ctx, CliTool::SurveyWater);
                    }

                    ui.separator();

                    if ui
                        .button("Road Shapes")
                        .on_hover_text("Trace slice road shapes from the strategic map")
                        .clicked()
                    {
                        self.run_cli_tool(
                            ctx,
                            CliTool::RoadShapes {
                                dry_run: self.settings.road_shapes_dry_run,
                            },
                        );
                    }
                    if ui
                        .checkbox(&mut self.settings.road_shapes_dry_run, "Dry run")
                        .changed()
                    {
                        settings_changed = true;
                    }
                });

                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Generate NPCs")
                        .on_hover_text("Generate a batch of NPCs for a place")
                        .clicked()
                    {
                        self.run_cli_tool(
                            ctx,
                            CliTool::GenNpcs {
                                place: self.settings.gen_npcs_place.clone(),
                                count: self.settings.gen_npcs_count,
                            },
                        );
                    }
                    ui.label(RichText::new("Place:").size(12.0).color(ORNAMENT_GOLD));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.settings.gen_npcs_place)
                                .desired_width(110.0)
                                .hint_text("yhlgrym"),
                        )
                        .lost_focus()
                    {
                        settings_changed = true;
                    }
                    ui.label(RichText::new("Count:").size(12.0).color(ORNAMENT_GOLD));
                    let count = ui.add(
                        egui::DragValue::new(&mut self.settings.gen_npcs_count).range(1..=1000),
                    );
                    if settled(&count) {
                        settings_changed = true;
                    }

                    ui.separator();

                    if ui
                        .button("Simulate Fights")
                        .on_hover_text("Run combat AI tuning simulations against each archetype")
                        .clicked()
                    {
                        self.run_cli_tool(
                            ctx,
                            CliTool::SimFights {
                                fights: self.settings.sim_fights_count,
                            },
                        );
                    }
                    ui.label(RichText::new("Fights:").size(12.0).color(ORNAMENT_GOLD));
                    let fights = ui.add(
                        egui::DragValue::new(&mut self.settings.sim_fights_count)
                            .range(1..=10_000)
                            .speed(10.0),
                    );
                    if settled(&fights) {
                        settings_changed = true;
                    }
                });

                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Custom varif-cli:")
                            .size(12.0)
                            .color(ORNAMENT_GOLD),
                    );
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.custom_cli_args)
                            .desired_width((ui.available_width() - 70.0).max(160.0))
                            .hint_text(
                                "e.g. bench-ai 50   or   sim-arms 200   or   check-data data",
                            ),
                    );
                    let enter =
                        response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Run").clicked() || enter {
                        let raw = self.custom_cli_args.clone();
                        self.run_cli_tool(ctx, CliTool::Custom(raw));
                    }
                });
            });

        if settings_changed {
            self.save_settings();
        }
    }

    fn draw_output_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        Frame::new()
            .fill(WARM_BLACK)
            .stroke(Stroke::new(1.0, BRONZE_DARK))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                // Header row with controls
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Output & Active Processes")
                            .size(14.5)
                            .strong()
                            .color(STAR_GOLD),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Clear").clicked() {
                            self.runner.clear_logs();
                        }
                        if ui.small_button("Copy").clicked() {
                            ctx.copy_text(self.runner.all_log_text());
                        }
                        ui.checkbox(&mut self.auto_scroll, "Auto-scroll");
                        if self
                            .runner
                            .jobs()
                            .iter()
                            .any(|j| j.status != JobStatus::Running)
                            && ui.small_button("Dismiss finished").clicked()
                        {
                            self.runner.prune_finished();
                        }
                    });
                });

                // Active / recent jobs strip
                if !self.runner.jobs().is_empty() {
                    ui.add_space(4.0);
                    let mut stop_id = None;
                    ui.horizontal_wrapped(|ui| {
                        for job in self.runner.jobs() {
                            let (fill, border, suffix) = match job.status {
                                JobStatus::Running => (CLIFF_TEAL, BLUE_MID, "running".to_string()),
                                JobStatus::Exited(0) => {
                                    (LACE_BLACK, VALLEY_GREEN, "done".to_string())
                                }
                                JobStatus::Exited(code) => {
                                    (HEARTH_DARK, CLOAK_MID, format!("exit {code}"))
                                }
                                JobStatus::Stopped => (CHARCOAL, SILVER_MID, "stopped".to_string()),
                            };
                            Frame::new()
                                .fill(fill)
                                .stroke(Stroke::new(1.0, border))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{} · {suffix}", job.label))
                                                .size(11.5)
                                                .color(IVORY),
                                        );
                                        if job.status == JobStatus::Running {
                                            let stop_btn = egui::Button::new(
                                                RichText::new("Stop")
                                                    .size(11.0)
                                                    .color(HIGHLIGHT_GOLD),
                                            )
                                            .fill(HEARTH_DARK)
                                            .stroke(Stroke::new(1.0, CLOAK_BRIGHT));
                                            if ui.add(stop_btn).clicked() {
                                                stop_id = Some(job.id);
                                            }
                                        }
                                    });
                                });
                        }
                    });
                    if let Some(id) = stop_id {
                        self.runner.stop(id);
                    }
                }

                ui.add_space(6.0);

                // Scrollable log body
                Frame::new()
                    .fill(VOID_INK)
                    .stroke(Stroke::new(1.0, CHARCOAL))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        let available = ui.available_height().max(110.0);
                        ScrollArea::vertical()
                            .max_height(available)
                            .stick_to_bottom(self.auto_scroll)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for line in self.runner.logs() {
                                    let (tag_color, text_color) = match line.kind {
                                        LineKind::Info => (STAR_GOLD, ORNAMENT_GOLD),
                                        LineKind::Stdout => (BLUE_MID, IVORY),
                                        LineKind::Stderr => (CLOAK_MID, PALE_SILVER),
                                        LineKind::Success => (VALLEY_GREEN, HIGHLIGHT_GOLD),
                                        LineKind::Error => (CLOAK_BRIGHT, CLOAK_BRIGHT),
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(
                                            RichText::new(format!("[{}]", line.source))
                                                .monospace()
                                                .size(11.5)
                                                .color(tag_color),
                                        );
                                        ui.label(
                                            RichText::new(&line.text)
                                                .monospace()
                                                .size(11.5)
                                                .color(text_color),
                                        );
                                    });
                                }
                            });
                    });
            });
    }
}

impl eframe::App for LauncherApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.runner.poll();
        if self.runner.running_count() > 0 {
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        egui::Panel::top("header")
            .frame(Frame::new().fill(VOID_INK))
            .show(ui, |ui| {
                self.draw_header(ui);
            });

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(VOID_INK)
                    .inner_margin(Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| {
                self.draw_launch_cards(ui, &ctx);
                ui.add_space(12.0);
                self.draw_settings_strip(ui);
                ui.add_space(12.0);
                self.draw_cli_tools(ui, &ctx);
                ui.add_space(12.0);
                self.draw_output_panel(ui, &ctx);
            });
    }
}

fn card_frame(border: Color32) -> Frame {
    Frame::new()
        .fill(WARM_BLACK)
        .stroke(Stroke::new(1.2, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
}

/// Whether a number field has a new value to save: when a drag ends, or
/// when a typed value is taken, but not on every frame of a drag.
fn settled(response: &egui::Response) -> bool {
    response.drag_stopped() || (response.changed() && !response.dragged())
}
