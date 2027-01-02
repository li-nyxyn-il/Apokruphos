//! Background process manager that spawns game, editor, and CLI processes
//! while streaming stdout/stderr into the launcher's live output console.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use eframe::egui;

use crate::workspace::{LaunchKind, LaunchSpec};

/// Maximum lines retained in the hub output console.
const MAX_LOG_LINES: usize = 4_000;

/// Severity/stream tag for a console output line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Info,
    Stdout,
    Stderr,
    Success,
    Error,
}

/// One line displayed in the launcher's live output log.
#[derive(Clone, Debug)]
pub struct LogLine {
    pub source: String,
    pub kind: LineKind,
    pub text: String,
}

/// Current lifecycle state of a tracked child process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Running,
    Exited(i32),
    Stopped,
}

/// A launched process tracked by the hub.
pub struct Job {
    pub id: u64,
    pub label: String,
    pub kind: LaunchKind,
    pub status: JobStatus,
    child: Option<Child>,
}

/// Owns spawned processes and collects their streamed output.
pub struct ProcessManager {
    next_id: u64,
    jobs: Vec<Job>,
    logs: VecDeque<LogLine>,
    tx: Sender<LogLine>,
    rx: Receiver<LogLine>,
}

impl Default for ProcessManager {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            next_id: 1,
            jobs: Vec::new(),
            logs: VecDeque::new(),
            tx,
            rx,
        }
    }
}

impl ProcessManager {
    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    pub fn logs(&self) -> &VecDeque<LogLine> {
        &self.logs
    }

    pub fn running_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| job.status == JobStatus::Running)
            .count()
    }

    pub fn clear_logs(&mut self) {
        self.logs.clear();
    }

    pub fn all_log_text(&self) -> String {
        self.logs
            .iter()
            .map(|line| format!("[{}] {}", line.source, line.text))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn push_note(
        &mut self,
        source: impl Into<String>,
        kind: LineKind,
        text: impl Into<String>,
    ) {
        self.push_line(LogLine {
            source: source.into(),
            kind,
            text: text.into(),
        });
    }

    /// Spawns `spec`. For [`LaunchKind::CliTerminal`], detaches the OS terminal
    /// window cleanly without piping its stdio; for all other launches, pipes
    /// stdout and stderr into the hub's live log.
    pub fn spawn(&mut self, spec: &LaunchSpec, ctx: Option<egui::Context>) {
        self.push_note(
            &spec.label,
            LineKind::Info,
            format!("$ {}  (in {})", spec.display_command(), spec.cwd.display()),
        );

        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args).current_dir(&spec.cwd);

        let piped = spec.kind != LaunchKind::CliTerminal;
        if piped {
            cmd.stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
        }

        match cmd.spawn() {
            Ok(mut child) => {
                if piped {
                    if let Some(stdout) = child.stdout.take() {
                        spawn_reader(
                            stdout,
                            spec.label.clone(),
                            LineKind::Stdout,
                            self.tx.clone(),
                            ctx.clone(),
                        );
                    }
                    if let Some(stderr) = child.stderr.take() {
                        spawn_reader(
                            stderr,
                            spec.label.clone(),
                            LineKind::Stderr,
                            self.tx.clone(),
                            ctx,
                        );
                    }
                    let id = self.next_id;
                    self.next_id += 1;
                    self.jobs.push(Job {
                        id,
                        label: spec.label.clone(),
                        kind: spec.kind,
                        status: JobStatus::Running,
                        child: Some(child),
                    });
                } else {
                    // The terminal runs on its own; wait on it in the
                    // background so it is reaped when it closes.
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    self.push_note(
                        &spec.label,
                        LineKind::Success,
                        "Opened interactive CLI in a terminal window.",
                    );
                }
            }
            Err(error) => {
                self.push_note(
                    &spec.label,
                    LineKind::Error,
                    format!("Failed to start `{}`: {error}", spec.program),
                );
            }
        }
    }

    /// Stops a running job by ID.
    pub fn stop(&mut self, id: u64) {
        let mut stopped_label = None;
        if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
            if let Some(child) = job.child.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
            job.child = None;
            job.status = JobStatus::Stopped;
            stopped_label = Some(job.label.clone());
        }
        if let Some(label) = stopped_label {
            self.push_note(label, LineKind::Info, "Process stopped by user.");
        }
    }

    /// Removes finished jobs from the status strip.
    pub fn prune_finished(&mut self) {
        self.jobs.retain(|job| job.status == JobStatus::Running);
    }

    /// Drains incoming log lines and checks whether any tracked process exited.
    /// Returns `true` if any output or status changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(line) = self.rx.try_recv() {
            self.push_line(line);
            changed = true;
        }
        let mut finished = Vec::new();
        for job in &mut self.jobs {
            let Some(child) = job.child.as_mut() else {
                continue;
            };
            match child.try_wait() {
                Ok(Some(status)) => {
                    let code = status.code().unwrap_or(-1);
                    job.status = JobStatus::Exited(code);
                    job.child = None;
                    finished.push((job.label.clone(), code));
                    changed = true;
                }
                Ok(None) => {}
                Err(error) => {
                    job.status = JobStatus::Exited(-1);
                    job.child = None;
                    finished.push((format!("{} ({error})", job.label), -1));
                    changed = true;
                }
            }
        }
        for (label, code) in finished {
            let (kind, msg) = if code == 0 {
                (LineKind::Success, "Finished cleanly (exit 0).".to_string())
            } else {
                (LineKind::Error, format!("Exited with status {code}."))
            };
            self.push_note(label, kind, msg);
        }
        changed
    }

    fn push_line(&mut self, line: LogLine) {
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    source: String,
    kind: LineKind,
    tx: Sender<LogLine>,
    ctx: Option<egui::Context>,
) {
    thread::spawn(move || {
        let buf = BufReader::new(reader);
        for line in buf.lines() {
            match line {
                Ok(text) => {
                    if tx
                        .send(LogLine {
                            source: source.clone(),
                            kind,
                            text,
                        })
                        .is_err()
                    {
                        break;
                    }
                    if let Some(ctx) = &ctx {
                        ctx.request_repaint();
                    }
                }
                Err(_) => break,
            }
        }
    });
}
