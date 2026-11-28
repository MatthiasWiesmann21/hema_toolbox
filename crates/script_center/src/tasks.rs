//! Built-in hema tasks implemented in Rust — fixed, safe system commands
//! with argv arrays (no shell strings). Each task is a sequence of steps
//! run one after another; output is streamed like script output.

use crate::scripts::RunEvent;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::thread;

pub struct TaskStep {
    pub program: &'static str,
    pub args: &'static [&'static str],
}

pub struct BuiltinTask {
    /// Stable key into the translation table.
    pub id: &'static str,
    pub needs_admin: bool,
    pub steps: &'static [TaskStep],
}

pub const TASKS: &[BuiltinTask] = &[
    BuiltinTask {
        id: "task_flush_dns",
        // Windows has required elevation for flushdns since 2024 updates.
        needs_admin: true,
        steps: &[TaskStep {
            program: "ipconfig",
            args: &["/flushdns"],
        }],
    },
    BuiltinTask {
        id: "task_show_network",
        needs_admin: false,
        steps: &[TaskStep {
            program: "ipconfig",
            args: &["/all"],
        }],
    },
    BuiltinTask {
        id: "task_restart_spooler",
        needs_admin: true,
        steps: &[
            TaskStep {
                program: "net",
                args: &["stop", "spooler", "/yes"],
            },
            TaskStep {
                program: "net",
                args: &["start", "spooler"],
            },
        ],
    },
    BuiltinTask {
        id: "task_system_info",
        needs_admin: false,
        steps: &[TaskStep {
            program: "systeminfo",
            args: &[],
        }],
    },
];

pub fn task(id: &str) -> Option<&'static BuiltinTask> {
    TASKS.iter().find(|t| t.id == id)
}

/// Runs the task's steps sequentially, streaming output lines.
pub fn run_streamed(task: &BuiltinTask) -> Receiver<RunEvent> {
    let (tx, rx) = channel();
    let steps: Vec<(String, Vec<String>)> = task
        .steps
        .iter()
        .map(|s| {
            (
                s.program.to_string(),
                s.args.iter().map(|a| a.to_string()).collect(),
            )
        })
        .collect();
    thread::spawn(move || {
        let start = std::time::Instant::now();
        let mut last_code = Some(0);
        for (program, args) in &steps {
            let _ = tx.send(RunEvent::Line {
                stderr: false,
                text: format!("> {program} {}", args.join(" ")),
            });
            let spawned = Command::new(program)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match spawned {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(RunEvent::SpawnError(format!("{program}: {e:#}")));
                    last_code = None;
                    continue;
                }
            };
            for (stderr, pipe) in [
                (false, child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>)),
                (true, child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>)),
            ] {
                if let Some(pipe) = pipe {
                    let tx = tx.clone();
                    thread::spawn(move || crate::scripts::stream_lines(pipe, stderr, tx));
                }
            }
            match child.wait() {
                Ok(status) => last_code = status.code(),
                Err(_) => last_code = None,
            }
        }
        let _ = tx.send(RunEvent::Done {
            code: last_code,
            elapsed_ms: start.elapsed().as_millis(),
        });
    });
    rx
}

/// Elevated run via wrapper batch + UAC (same mechanism as scripts).
pub fn run_elevated(task: &BuiltinTask, out_dir: &std::path::Path) -> anyhow::Result<crate::scripts::ElevatedRun> {
    use anyhow::Context;
    use std::fmt::Write as _;
    std::fs::create_dir_all(out_dir)?;
    let output_file = out_dir.join(format!("hema_task_{}.log", std::process::id()));
    let wrapper = out_dir.join(format!("hema_task_{}.cmd", std::process::id()));
    let _ = std::fs::remove_file(&output_file);

    let mut body = String::new();
    for step in task.steps {
        let mut line = step.program.to_string();
        for a in step.args {
            write!(line, " {a}").unwrap();
        }
        writeln!(body, "{line} >>\"{}\" 2>&1", output_file.display()).unwrap();
    }
    let content = format!(
        "@echo off\r\nchcp 65001>nul\r\n{body}echo {}%ERRORLEVEL%>>\"{}\"\r\n",
        crate::scripts::DONE_SENTINEL,
        output_file.display()
    );
    std::fs::write(&wrapper, content).context("could not write task wrapper")?;

    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!(
                "Start-Process -FilePath cmd.exe -ArgumentList '/c','\"\"{}\"\"' -Verb RunAs -WindowStyle Hidden",
                wrapper.display()
            ),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("could not start elevated process")?;
    Ok(crate::scripts::ElevatedRun { output_file })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_task_ids_unique_and_steps_have_programs() {
        let mut ids: Vec<_> = TASKS.iter().map(|t| t.id).collect();
        let len = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), len);
        assert!(TASKS.iter().all(|t| t.steps.iter().all(|s| !s.program.is_empty())));
    }

    #[test]
    fn network_task_streams_output() {
        let t = task("task_show_network").unwrap();
        let rx = run_streamed(t);
        let mut got_line = false;
        let mut done = false;
        for ev in rx {
            match ev {
                RunEvent::Line { .. } => got_line = true,
                RunEvent::Done { .. } => {
                    done = true;
                    break;
                }
                RunEvent::SpawnError(e) => panic!("spawn error: {e}"),
            }
        }
        assert!(got_line && done);
    }
}
