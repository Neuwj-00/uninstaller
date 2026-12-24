//! Swappable Terminal User Interface (TUI) frontend.
//!
//! This entire directory is isolated from [`uninstaller::engine`] and can be replaced
//! by a GUI (GTK4, egui, Iced, Tauri, Slint) or CLI frontend without touching the engine.

mod input;
mod state;
mod theme;
mod views;

use crossterm::{
    event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use input::{handle_key, handle_mouse, UiAction};
use ratatui::{
    backend::{Backend, CrosstermBackend},
    Terminal,
};
use state::{ScreenMode, ToastKind, UiState};
use std::{
    error::Error,
    io,
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use uninstaller::engine::{
    executor::CancelHandle,
    models::{AuthRequirement, BackendKind, ExecutionEvent, Package, RemovalPlan},
    UninstallerEngine,
};

type ListMsg = (BackendKind, u64, Result<Vec<Package>, String>);
type PlanMsg = (u64, RemovalPlan);

struct ActiveExec {
    rx: mpsc::Receiver<ExecutionEvent>,
    cancel: CancelHandle,
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

fn restore_terminal() {
    let _ = disable_raw_mode();
    let mut stdout = io::stdout();
    let _ = execute!(stdout, LeaveAlternateScreen, DisableMouseCapture);
    let _ = execute!(stdout, crossterm::cursor::Show);
}

pub fn run(engine: UninstallerEngine) -> Result<(), Box<dyn Error>> {
    let orig_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        restore_terminal();
        orig_hook(panic_info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let _guard = TerminalGuard;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let mut ui = UiState::new(engine);

    let res = event_loop(&mut terminal, &mut ui);

    drop(terminal);
    drop(_guard);

    res?;
    Ok(())
}

fn event_loop<B: Backend + io::Write>(
    terminal: &mut Terminal<B>,
    ui: &mut UiState,
) -> io::Result<()> {
    let (list_tx, list_rx) = mpsc::channel::<ListMsg>();
    let (plan_tx, plan_rx) = mpsc::channel::<PlanMsg>();
    let mut active_exec: Option<ActiveExec> = None;

    spawn_list_load(ui, &list_tx);

    loop {
        ui.tick = ui.tick.wrapping_add(1);
        ui.clear_expired_timers();

        // 1. Drain completed catalog loads
        while let Ok((kind, generation, result)) = list_rx.try_recv() {
            ui.apply_loaded_packages(kind, generation, result);
        }

        // 2. Drain completed removal plans
        while let Ok((generation, plan)) = plan_rx.try_recv() {
            if generation == ui.plan_gen && ui.screen == ScreenMode::Confirm {
                ui.confirm.loading_plan = false;
                ui.confirm.plan = Some(plan);
                ui.confirm.leftover_cursor = 0;
            }
        }

        // 3. Drain streaming execution events from engine
        let mut exec_finished = false;
        if let Some(exec) = active_exec.as_ref() {
            while let Ok(ev) = exec.rx.try_recv() {
                match ev {
                    ExecutionEvent::PhaseChanged(phase) => {
                        ui.exec.phase = phase;
                    }
                    ExecutionEvent::OutputLine {
                        text,
                        overwrite_last,
                    } => {
                        ui.exec.push_line(text, overwrite_last);
                    }
                    ExecutionEvent::LeftoverCleaned { .. } => {}
                    ExecutionEvent::Finished(summary) => {
                        ui.exec.summary = Some(summary);
                        ui.exec.interrupt_armed_at = None;
                        ui.screen = ScreenMode::Done;
                        exec_finished = true;
                    }
                }
            }
        }
        if exec_finished {
            active_exec = None;
        }

        terminal.draw(|f| views::draw(f, ui))?;

        let is_animating =
            active_exec.is_some() || ui.loading_packages || ui.confirm.loading_plan;
        let poll_ms = if is_animating { 40 } else { 50 };
        if !event::poll(Duration::from_millis(poll_ms))? {
            continue;
        }

        let action = match event::read()? {
            Event::Key(key) => {
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                handle_key(ui, key)
            }
            Event::Mouse(mouse) => handle_mouse(ui, mouse),
            Event::Resize(_, _) => UiAction::None,
            _ => UiAction::None,
        };

        match action {
            UiAction::None => {}
            UiAction::Quit => return Ok(()),
            UiAction::ReloadActiveBackend => spawn_list_load(ui, &list_tx),
            UiAction::BuildRemovalPlan => spawn_plan_build(ui, &plan_tx),
            UiAction::ExecuteConfirmedPlan => {
                begin_execution(terminal, ui, &mut active_exec)?;
            }
            UiAction::InterruptExecution => {
                if let Some(exec) = active_exec.as_ref() {
                    if let Some(armed) = ui.exec.interrupt_armed_at {
                        if armed.elapsed() < Duration::from_secs(3) {
                            exec.cancel.request_interrupt();
                            ui.exec.push_line(
                                "[Sent SIGINT to running process]".to_string(),
                                false,
                            );
                            ui.exec.interrupt_armed_at = None;
                            continue;
                        }
                    }
                    ui.exec.interrupt_armed_at = Some(Instant::now());
                }
            }
        }
    }
}

fn spawn_list_load(ui: &mut UiState, tx: &mpsc::Sender<ListMsg>) {
    let Some(kind) = ui.active_kind() else {
        return;
    };
    ui.load_gen = ui.load_gen.wrapping_add(1);
    ui.loading_packages = true;
    ui.list_error = None;
    let engine = ui.engine.clone();
    let generation = ui.load_gen;
    let tx = tx.clone();

    thread::spawn(move || {
        let res = engine.load_packages(kind).map_err(|e| e.to_string());
        let _ = tx.send((kind, generation, res));
    });
}

fn spawn_plan_build(ui: &UiState, tx: &mpsc::Sender<PlanMsg>) {
    let Some(kind) = ui.active_kind() else {
        return;
    };
    let engine = ui.engine.clone();
    let target_ids = ui.queued_ids.clone();
    let mode = ui.confirm.mode;
    let catalog = ui.active_packages().to_vec();
    let generation = ui.plan_gen;
    let tx = tx.clone();

    thread::spawn(move || {
        let plan = engine.plan_removal(kind, &target_ids, mode, &catalog);
        let _ = tx.send((generation, plan));
    });
}

fn begin_execution<B: Backend + io::Write>(
    terminal: &mut Terminal<B>,
    ui: &mut UiState,
    active_exec: &mut Option<ActiveExec>,
) -> io::Result<()> {
    let Some(plan) = ui.confirm.plan.clone() else {
        return Ok(());
    };

    // Ask engine if sudo auth is required; TUI handles interactive TTY auth cleanly.
    if ui.engine.check_auth_requirement(plan.backend) == AuthRequirement::Required {
        disable_raw_mode()?;
        execute!(
            terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        )?;
        terminal.show_cursor()?;

        println!(
            "\nAuthentication required to execute:\n  {}\n",
            plan.command_preview
        );
        let auth_ok = Command::new("sudo")
            .arg("-v")
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        enable_raw_mode()?;
        execute!(
            terminal.backend_mut(),
            EnterAlternateScreen,
            EnableMouseCapture
        )?;
        terminal.hide_cursor()?;
        terminal.clear()?;

        if !auth_ok {
            ui.screen = ScreenMode::Normal;
            ui.set_toast("Sudo authentication failed or cancelled", ToastKind::Error);
            return Ok(());
        }
    }

    ui.exec = Default::default();
    ui.exec.command = plan.command_preview.clone();
    ui.exec.package_count = plan.target_ids.len();
    ui.exec.started_at = Some(Instant::now());
    ui.screen = ScreenMode::Executing;

    let (rx, cancel) = ui.engine.execute_plan(plan);
    *active_exec = Some(ActiveExec { rx, cancel });
    Ok(())
}
