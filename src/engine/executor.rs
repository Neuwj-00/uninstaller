use crate::engine::backends::build_backend;
use crate::engine::history::record_history;
use crate::engine::leftovers::safe_delete_leftover;
use crate::engine::models::{
    ExecutionEvent, ExecutionPhase, ExecutionSummary, RemovalPlan, SimulationResult,
};
use crate::engine::safety::validate_package_ids;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    mpsc, Arc,
};
use std::thread;
use std::time::{Duration, Instant};

/// Thread-safe handle allowing any frontend (TUI or GUI) to request graceful SIGINT cancellation.
#[derive(Clone, Default)]
pub struct CancelHandle {
    child_pid: Arc<AtomicU32>,
}

impl CancelHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends SIGINT to the currently running child process (if any).
    pub fn request_interrupt(&self) -> bool {
        let pid = self.child_pid.load(Ordering::SeqCst);
        if pid == 0 {
            return false;
        }
        Command::new("kill")
            .args(["-INT", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    fn set_pid(&self, pid: u32) {
        self.child_pid.store(pid, Ordering::SeqCst);
    }

    fn clear_pid(&self) {
        self.child_pid.store(0, Ordering::SeqCst);
    }
}

/// Spawns asynchronous execution of a verified `RemovalPlan`, streaming structured
/// `ExecutionEvent`s back to any frontend via `mpsc::Receiver<ExecutionEvent>`.
pub fn spawn_execution(
    plan: RemovalPlan,
) -> (mpsc::Receiver<ExecutionEvent>, CancelHandle) {
    let (tx, rx) = mpsc::channel();
    let cancel = CancelHandle::new();
    let cancel_worker = cancel.clone();

    thread::spawn(move || {
        execute_plan_blocking(plan, tx, cancel_worker);
    });

    (rx, cancel)
}

fn execute_plan_blocking(
    plan: RemovalPlan,
    tx: mpsc::Sender<ExecutionEvent>,
    cancel: CancelHandle,
) {
    let started = Instant::now();

    // Final defense-in-depth validation before launching process
    if let Err(bad) = validate_package_ids(&plan.target_ids) {
        let _ = tx.send(ExecutionEvent::OutputLine {
            text: format!("ERROR: Blocked invalid package identifier(s): {}", bad.join(", ")),
            overwrite_last: false,
        });
        let _ = tx.send(ExecutionEvent::Finished(ExecutionSummary {
            success: false,
            exit_code: None,
            removed_count: 0,
            leftovers_removed: 0,
            freed_bytes: 0,
            elapsed: started.elapsed(),
            reinstall_command: plan.reinstall_command,
        }));
        return;
    }

    let _ = tx.send(ExecutionEvent::PhaseChanged(ExecutionPhase::RemovingPackages));

    let backend = build_backend(plan.backend);
    let mut cmd = backend.build_remove_command(&plan.target_ids, plan.mode);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let _ = tx.send(ExecutionEvent::OutputLine {
                text: format!("ERROR: Failed to launch package manager: {err}"),
                overwrite_last: false,
            });
            let _ = tx.send(ExecutionEvent::Finished(ExecutionSummary {
                success: false,
                exit_code: None,
                removed_count: 0,
                leftovers_removed: 0,
                freed_bytes: 0,
                elapsed: started.elapsed(),
                reinstall_command: plan.reinstall_command,
            }));
            return;
        }
    };

    cancel.set_pid(child.id());

    let stdout_thread = child
        .stdout
        .take()
        .map(|out| spawn_stream_reader(out, tx.clone()));
    let stderr_thread = child
        .stderr
        .take()
        .map(|err| spawn_stream_reader(err, tx.clone()));

    let status = child.wait();
    cancel.clear_pid();

    if let Some(h) = stdout_thread {
        let _ = h.join();
    }
    if let Some(h) = stderr_thread {
        let _ = h.join();
    }

    let (success, exit_code) = match status {
        Ok(st) => {
            let _ = tx.send(ExecutionEvent::OutputLine {
                text: String::new(),
                overwrite_last: false,
            });
            let _ = tx.send(ExecutionEvent::OutputLine {
                text: format!("[Package manager exited: {st}]"),
                overwrite_last: false,
            });
            (st.success(), st.code())
        }
        Err(err) => {
            let _ = tx.send(ExecutionEvent::OutputLine {
                text: format!("ERROR waiting for process: {err}"),
                overwrite_last: false,
            });
            (false, None)
        }
    };

    let mut leftovers_removed = 0usize;
    let mut leftover_freed = 0u64;

    // Only clean selected user leftovers if the package removal itself succeeded!
    let selected_leftovers: Vec<_> = plan
        .leftovers
        .iter()
        .filter(|l| l.selected)
        .cloned()
        .collect();

    if success && !selected_leftovers.is_empty() {
        let _ = tx.send(ExecutionEvent::PhaseChanged(
            ExecutionPhase::CleaningLeftovers,
        ));
        let _ = tx.send(ExecutionEvent::OutputLine {
            text: format!(
                "\n[Cleaning {} selected leftover path(s)...]",
                selected_leftovers.len()
            ),
            overwrite_last: false,
        });

        for item in &selected_leftovers {
            match safe_delete_leftover(&item.path) {
                Ok(()) => {
                    leftovers_removed += 1;
                    leftover_freed = leftover_freed.saturating_add(item.size_bytes);
                    let _ = tx.send(ExecutionEvent::OutputLine {
                        text: format!("  ✓ Removed {}", item.path.display()),
                        overwrite_last: false,
                    });
                    let _ = tx.send(ExecutionEvent::LeftoverCleaned {
                        path: item.path.clone(),
                        freed_bytes: item.size_bytes,
                        error: None,
                    });
                }
                Err(err) => {
                    let _ = tx.send(ExecutionEvent::OutputLine {
                        text: format!("  ✕ Skipped {}: {err}", item.path.display()),
                        overwrite_last: false,
                    });
                    let _ = tx.send(ExecutionEvent::LeftoverCleaned {
                        path: item.path.clone(),
                        freed_bytes: 0,
                        error: Some(err),
                    });
                }
            }
        }
    }

    let removed_count = if success {
        match &plan.simulation {
            SimulationResult::Verified { total_packages, .. } => total_packages.len(),
            _ => plan.target_ids.len(),
        }
    } else {
        0
    };

    let total_freed = if success {
        plan.total_reclaimed_bytes.saturating_add(leftover_freed)
    } else {
        0
    };

    if success {
        let _ = tx.send(ExecutionEvent::PhaseChanged(
            ExecutionPhase::RecordingHistory,
        ));
        record_history(
            plan.backend.as_str(),
            plan.mode.label(),
            total_freed,
            &plan.target_names,
            &plan.reinstall_command,
        );
    }

    let _ = tx.send(ExecutionEvent::PhaseChanged(ExecutionPhase::Completed));
    let _ = tx.send(ExecutionEvent::Finished(ExecutionSummary {
        success,
        exit_code,
        removed_count,
        leftovers_removed,
        freed_bytes: total_freed,
        elapsed: started.elapsed().max(Duration::from_millis(1)),
        reinstall_command: plan.reinstall_command,
    }));
}

fn spawn_stream_reader<R: Read + Send + 'static>(
    mut reader: R,
    tx: mpsc::Sender<ExecutionEvent>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buf = [0u8; 1024];
        let mut line_buf: Vec<u8> = Vec::new();
        let mut last_was_cr = false;

        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'\n' {
                            let text = strip_ansi(&String::from_utf8_lossy(&line_buf));
                            let _ = tx.send(ExecutionEvent::OutputLine {
                                text,
                                overwrite_last: false,
                            });
                            line_buf.clear();
                            last_was_cr = false;
                        } else if b == b'\r' {
                            if !line_buf.is_empty() {
                                let text = strip_ansi(&String::from_utf8_lossy(&line_buf));
                                let _ = tx.send(ExecutionEvent::OutputLine {
                                    text,
                                    overwrite_last: true,
                                });
                                line_buf.clear();
                            }
                            last_was_cr = true;
                        } else {
                            last_was_cr = false;
                            line_buf.push(b);
                        }
                    }
                }
            }
        }

        if !line_buf.is_empty() {
            let text = strip_ansi(&String::from_utf8_lossy(&line_buf));
            let _ = tx.send(ExecutionEvent::OutputLine {
                text,
                overwrite_last: last_was_cr,
            });
        }
    })
}

pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if matches!(chars.peek(), Some('[')) {
                chars.next();
                for seq_c in chars.by_ref() {
                    if ('@'..='~').contains(&seq_c) {
                        break;
                    }
                }
            } else if matches!(chars.peek(), Some(']')) {
                chars.next();
                while let Some(osc_c) = chars.next() {
                    if osc_c == '\x07' {
                        break;
                    }
                    if osc_c == '\x1b' && matches!(chars.peek(), Some('\\')) {
                        chars.next();
                        break;
                    }
                }
            }
        } else if !c.is_control() || c == '\t' {
            out.push(c);
        }
    }

    out
}
