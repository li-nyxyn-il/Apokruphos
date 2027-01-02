//! Workspace discovery and command construction for launching the game,
//! editor, interactive CLI terminal, and one-shot CLI utilities.

use std::env;
use std::path::{Path, PathBuf};

use crate::config::{BuildProfile, LauncherSettings};

/// What kind of process a [`LaunchSpec`] starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchKind {
    Game,
    Editor,
    CliTerminal,
    CliTool,
}

/// A fully resolved command ready to spawn (or test without spawning).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub label: String,
    pub kind: LaunchKind,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

impl LaunchSpec {
    /// Human-readable command preview for logs and tooltips.
    pub fn display_command(&self) -> String {
        let mut parts = Vec::with_capacity(self.args.len() + 1);
        parts.push(quote_if_needed(&self.program));
        parts.extend(self.args.iter().map(|a| quote_if_needed(a)));
        parts.join(" ")
    }
}

/// Where the launcher runs binaries from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceMode {
    /// Inside the Rust workspace (`varif-game/`), launching via `cargo run` so
    /// source changes build automatically for the selected profile.
    CargoWorkspace(PathBuf),
    /// Distributed alongside prebuilt `varif-bevy` and `varif-cli` binaries.
    Standalone(PathBuf),
}

impl WorkspaceMode {
    /// Working directory passed to spawned commands.
    pub fn root(&self) -> &Path {
        match self {
            WorkspaceMode::CargoWorkspace(dir) | WorkspaceMode::Standalone(dir) => dir,
        }
    }

    pub fn is_workspace(&self) -> bool {
        matches!(self, WorkspaceMode::CargoWorkspace(_))
    }

    /// Checks whether the configured world data folder exists under this root.
    pub fn world_exists(&self, settings: &LauncherSettings) -> bool {
        let world = settings.world_path();
        if world.is_absolute() {
            world.exists()
        } else {
            self.root().join(world).exists()
        }
    }
}

/// Discovers the `varif-game` workspace folder starting from `cwd`, the
/// launcher binary's directory, or the compile-time manifest directory.
pub fn discover_workspace() -> WorkspaceMode {
    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd);
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.to_path_buf());
        }
    }
    let compile_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    candidates.push(compile_root);

    for start in &candidates {
        if let Some(found) = find_workspace_from(start) {
            return WorkspaceMode::CargoWorkspace(found);
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            return WorkspaceMode::Standalone(parent.to_path_buf());
        }
    }
    WorkspaceMode::Standalone(env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// Walks ancestors (and checks `<dir>/varif-game`) looking for a `varif-game`
/// Cargo workspace containing both `varif-bevy` and `varif-cli`.
pub fn find_workspace_from(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors() {
        if is_varif_workspace(dir) {
            return Some(dir.to_path_buf());
        }
        let nested = dir.join("varif-game");
        if is_varif_workspace(&nested) {
            return Some(nested);
        }
    }
    None
}

fn is_varif_workspace(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file()
        && dir.join("crates/varif-bevy/Cargo.toml").is_file()
        && dir.join("crates/varif-cli/Cargo.toml").is_file()
}

/// One-click CLI utilities offered in the hub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliTool {
    CheckDataStrict,
    TownGround,
    SurveyWater,
    RoadShapes { dry_run: bool },
    GenNpcs { place: String, count: u32 },
    SimFights { fights: u32 },
    Custom(String),
}

/// Builds the command for launching the Bevy game.
pub fn game_spec(mode: &WorkspaceMode, settings: &LauncherSettings) -> LaunchSpec {
    let world = path_string(&settings.world_path());
    let app_args = vec![
        "--view".to_string(),
        settings.game_view.cli_arg().to_string(),
        world,
    ];
    build_binary_spec(
        mode,
        settings.profile,
        "varif-bevy",
        "varif-bevy",
        format!(
            "Game ({}, {})",
            settings.game_view.label(),
            settings.profile.label()
        ),
        LaunchKind::Game,
        app_args,
    )
}

/// Builds the command for launching the Bevy world & NPC editor (`--edit`).
pub fn editor_spec(mode: &WorkspaceMode, settings: &LauncherSettings) -> LaunchSpec {
    let world = path_string(&settings.world_path());
    let app_args = vec!["--edit".to_string(), world];
    build_binary_spec(
        mode,
        settings.profile,
        "varif-bevy",
        "varif-bevy",
        format!("Editor ({})", settings.profile.label()),
        LaunchKind::Editor,
        app_args,
    )
}

/// Builds the inner command for running the interactive `varif-cli` rules
/// shell (before wrapping in an OS terminal window).
pub fn interactive_cli_inner_spec(mode: &WorkspaceMode, settings: &LauncherSettings) -> LaunchSpec {
    let world = path_string(&settings.world_path());
    build_binary_spec(
        mode,
        settings.profile,
        "varif-cli",
        "varif",
        format!("Interactive CLI ({})", settings.profile.label()),
        LaunchKind::CliTerminal,
        vec![world],
    )
}

/// Wraps [`interactive_cli_inner_spec`] in a native OS terminal window so the
/// user gets a full interactive console session.
pub fn interactive_cli_terminal_spec(
    mode: &WorkspaceMode,
    settings: &LauncherSettings,
) -> Result<LaunchSpec, String> {
    let inner = interactive_cli_inner_spec(mode, settings);
    wrap_in_terminal(&inner)
}

/// Builds a command for running a one-shot `varif-cli` tool with captured
/// stdout/stderr inside the hub.
pub fn cli_tool_spec(
    mode: &WorkspaceMode,
    settings: &LauncherSettings,
    tool: &CliTool,
) -> Result<LaunchSpec, String> {
    let data = path_string(&settings.data_root());
    let (label, app_args) = match tool {
        CliTool::CheckDataStrict => (
            "check-data --strict".to_string(),
            vec!["check-data".to_string(), "--strict".to_string(), data],
        ),
        CliTool::TownGround => (
            "town-ground".to_string(),
            vec!["town-ground".to_string(), data],
        ),
        CliTool::SurveyWater => (
            "survey-water".to_string(),
            vec!["survey-water".to_string(), "--data".to_string(), data],
        ),
        CliTool::RoadShapes { dry_run } => {
            let mut args = vec!["road-shapes".to_string()];
            if *dry_run {
                args.push("--dry-run".to_string());
            }
            args.push("--data".to_string());
            args.push(data);
            let label = if *dry_run {
                "road-shapes --dry-run".to_string()
            } else {
                "road-shapes".to_string()
            };
            (label, args)
        }
        CliTool::GenNpcs { place, count } => {
            let place = place.trim();
            if place.is_empty() {
                return Err("Enter a place key (for example: yhlgrym) for gen-npcs.".to_string());
            }
            let count = (*count).clamp(1, 1000);
            (
                format!("gen-npcs ({place}, {count})"),
                vec![
                    "gen-npcs".to_string(),
                    "--place".to_string(),
                    place.to_string(),
                    "--count".to_string(),
                    count.to_string(),
                    "--data".to_string(),
                    data,
                ],
            )
        }
        CliTool::SimFights { fights } => {
            let fights = (*fights).max(1);
            (
                format!("sim-fights ({fights})"),
                vec!["sim-fights".to_string(), fights.to_string()],
            )
        }
        CliTool::Custom(raw) => {
            let parsed = split_args(raw)?;
            if parsed.is_empty() {
                return Err("Enter a varif-cli subcommand or arguments to run.".to_string());
            }
            (format!("varif {}", parsed[0]), parsed)
        }
    };

    Ok(build_binary_spec(
        mode,
        settings.profile,
        "varif-cli",
        "varif",
        label,
        LaunchKind::CliTool,
        app_args,
    ))
}

fn build_binary_spec(
    mode: &WorkspaceMode,
    profile: BuildProfile,
    package: &str,
    bin_name: &str,
    label: String,
    kind: LaunchKind,
    app_args: Vec<String>,
) -> LaunchSpec {
    match mode {
        WorkspaceMode::CargoWorkspace(root) => {
            let mut args = vec!["run".to_string()];
            if profile == BuildProfile::Release {
                args.push("--release".to_string());
            }
            args.push("-p".to_string());
            args.push(package.to_string());
            if !app_args.is_empty() {
                args.push("--".to_string());
                args.extend(app_args);
            }
            LaunchSpec {
                label,
                kind,
                program: "cargo".to_string(),
                args,
                cwd: root.clone(),
            }
        }
        WorkspaceMode::Standalone(dir) => {
            let exe_name = format!("{bin_name}{}", env::consts::EXE_SUFFIX);
            let candidate = dir.join(&exe_name);
            let program = if candidate.is_file() {
                path_string(&candidate)
            } else {
                exe_name
            };
            LaunchSpec {
                label,
                kind,
                program,
                args: app_args,
                cwd: dir.clone(),
            }
        }
    }
}

/// Splits a command string by whitespace, respecting single and double quotes.
pub fn split_args(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut has_token = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        match ch {
            '\\' if !in_single => {
                escaped = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                has_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }

    if in_single || in_double {
        return Err("Unclosed quote in CLI arguments.".to_string());
    }
    if escaped {
        current.push('\\');
        has_token = true;
    }
    if has_token {
        args.push(current);
    }
    Ok(args)
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn quote_if_needed(text: &str) -> String {
    if text.is_empty()
        || text
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\''))
    {
        format!("\"{}\"", text.replace('"', "\\\""))
    } else {
        text.to_string()
    }
}

#[cfg(target_os = "windows")]
fn wrap_in_terminal(inner: &LaunchSpec) -> Result<LaunchSpec, String> {
    let command = inner.display_command();
    let cwd = path_string(&inner.cwd);
    // Prefer Windows Terminal (`wt`) when installed, otherwise `cmd /C start`.
    if command_on_path("wt.exe") {
        Ok(LaunchSpec {
            label: inner.label.clone(),
            kind: LaunchKind::CliTerminal,
            program: "wt.exe".to_string(),
            args: vec![
                "-d".to_string(),
                cwd,
                "--title".to_string(),
                "Apokruphos CLI".to_string(),
                "cmd".to_string(),
                "/K".to_string(),
                command,
            ],
            cwd: inner.cwd.clone(),
        })
    } else {
        Ok(LaunchSpec {
            label: inner.label.clone(),
            kind: LaunchKind::CliTerminal,
            program: "cmd".to_string(),
            args: vec![
                "/C".to_string(),
                "start".to_string(),
                "Apokruphos CLI".to_string(),
                "cmd".to_string(),
                "/K".to_string(),
                command,
            ],
            cwd: inner.cwd.clone(),
        })
    }
}

#[cfg(target_os = "macos")]
fn wrap_in_terminal(inner: &LaunchSpec) -> Result<LaunchSpec, String> {
    let cwd = shell_quote(&path_string(&inner.cwd));
    let cmd = shell_command(inner);
    let script = format!(
        "tell application \"Terminal\" to do script \"cd {} && {}\"",
        escape_applescript(&cwd),
        escape_applescript(&cmd)
    );
    Ok(LaunchSpec {
        label: inner.label.clone(),
        kind: LaunchKind::CliTerminal,
        program: "osascript".to_string(),
        args: vec!["-e".to_string(), script],
        cwd: inner.cwd.clone(),
    })
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn wrap_in_terminal(inner: &LaunchSpec) -> Result<LaunchSpec, String> {
    let shell_cmd = format!(
        "{}; echo; read -n 1 -s -r -p \"Press any key to close...\"",
        shell_command(inner)
    );
    let env_term = env::var("TERMINAL").ok().filter(|s| !s.trim().is_empty());
    let candidates: Vec<&str> = env_term
        .as_deref()
        .into_iter()
        .chain([
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
            "alacritty",
            "kitty",
            "wezterm",
            "xterm",
        ])
        .collect();

    for term in candidates {
        if !command_on_path(term) {
            continue;
        }
        let args = match term {
            "gnome-terminal" => vec![
                "--".to_string(),
                "bash".to_string(),
                "-lc".to_string(),
                shell_cmd,
            ],
            "wezterm" => vec![
                "start".to_string(),
                "--".to_string(),
                "bash".to_string(),
                "-lc".to_string(),
                shell_cmd,
            ],
            "kitty" => vec!["bash".to_string(), "-lc".to_string(), shell_cmd],
            _ => vec![
                "-e".to_string(),
                "bash".to_string(),
                "-lc".to_string(),
                shell_cmd,
            ],
        };
        return Ok(LaunchSpec {
            label: inner.label.clone(),
            kind: LaunchKind::CliTerminal,
            program: term.to_string(),
            args,
            cwd: inner.cwd.clone(),
        });
    }

    Err(format!(
        "No terminal emulator found on PATH. Run `{}` in a terminal.",
        inner.display_command()
    ))
}

#[cfg(not(target_os = "macos"))]
fn command_on_path(name: &str) -> bool {
    let Some(paths) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&paths).any(|dir| dir.join(name).is_file())
}

#[cfg(not(target_os = "windows"))]
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(not(target_os = "windows"))]
fn shell_command(spec: &LaunchSpec) -> String {
    let mut parts = Vec::with_capacity(spec.args.len() + 1);
    parts.push(shell_quote(&spec.program));
    parts.extend(spec.args.iter().map(|arg| shell_quote(arg)));
    parts.join(" ")
}

#[cfg(target_os = "macos")]
fn escape_applescript(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameView;

    #[test]
    fn finds_this_workspace_from_crate_and_repo_root() {
        let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let expected = crate_dir.join("../..").canonicalize().unwrap();

        let from_crate = find_workspace_from(&crate_dir)
            .unwrap()
            .canonicalize()
            .unwrap();
        assert_eq!(from_crate, expected);

        let repo_root = expected.parent().unwrap();
        let from_repo = find_workspace_from(repo_root)
            .unwrap()
            .canonicalize()
            .unwrap();
        assert_eq!(from_repo, expected);
    }

    #[test]
    fn builds_expected_game_editor_and_cli_commands() {
        let mode = WorkspaceMode::CargoWorkspace(PathBuf::from("/ws/varif-game"));
        let settings = LauncherSettings {
            profile: BuildProfile::Release,
            game_view: GameView::ThreeD,
            data_dir: "data".to_string(),
            ..Default::default()
        };

        let game = game_spec(&mode, &settings);
        assert_eq!(game.program, "cargo");
        assert_eq!(
            game.args,
            [
                "run",
                "--release",
                "-p",
                "varif-bevy",
                "--",
                "--view",
                "3d",
                "data/world"
            ]
        );

        let editor = editor_spec(&mode, &settings);
        assert_eq!(
            editor.args,
            [
                "run",
                "--release",
                "-p",
                "varif-bevy",
                "--",
                "--edit",
                "data/world"
            ]
        );

        let cli = interactive_cli_inner_spec(&mode, &settings);
        assert_eq!(
            cli.args,
            ["run", "--release", "-p", "varif-cli", "--", "data/world"]
        );

        let check = cli_tool_spec(&mode, &settings, &CliTool::CheckDataStrict).unwrap();
        assert_eq!(
            check.args,
            [
                "run",
                "--release",
                "-p",
                "varif-cli",
                "--",
                "check-data",
                "--strict",
                "data"
            ]
        );

        let survey = cli_tool_spec(&mode, &settings, &CliTool::SurveyWater).unwrap();
        assert_eq!(
            survey.args,
            [
                "run",
                "--release",
                "-p",
                "varif-cli",
                "--",
                "survey-water",
                "--data",
                "data"
            ]
        );

        let npcs = cli_tool_spec(
            &mode,
            &settings,
            &CliTool::GenNpcs {
                place: "yhlgrym".to_string(),
                count: 6,
            },
        )
        .unwrap();
        assert_eq!(
            npcs.args,
            [
                "run",
                "--release",
                "-p",
                "varif-cli",
                "--",
                "gen-npcs",
                "--place",
                "yhlgrym",
                "--count",
                "6",
                "--data",
                "data",
            ]
        );
    }

    #[test]
    fn standalone_mode_invokes_binaries_directly() {
        let mode = WorkspaceMode::Standalone(PathBuf::from("/opt/apokruphos"));
        let settings = LauncherSettings {
            game_view: GameView::TwoD,
            ..Default::default()
        };
        let game = game_spec(&mode, &settings);
        assert!(game.program.starts_with("varif-bevy"));
        assert_eq!(game.args, ["--view", "2d", "data/world"]);
    }

    #[test]
    fn split_args_handles_quotes_and_rejects_unclosed() {
        assert_eq!(
            split_args("gen-npcs --place \"sthepenhall\" --count 4").unwrap(),
            ["gen-npcs", "--place", "sthepenhall", "--count", "4"]
        );
        assert_eq!(
            split_args("check-data 'my data/folder'").unwrap(),
            ["check-data", "my data/folder"]
        );
        assert!(split_args("check-data \"unterminated").is_err());
    }
}
