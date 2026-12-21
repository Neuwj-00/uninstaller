// Copyright (C) 2026 Neuwj
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.

pub mod app;
pub mod managers;
pub mod safety;
pub mod search;
pub mod ui;

use app::{App, InputMode, SimStatus, StatusKind};
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use managers::{ManagerKind, Package, PackageDetails, SimulationResult};
use ratatui::{
    backend::{Backend, CrosstermBackend},
    Terminal,
};
use std::{
    error::Error,
    io::{self, Read},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

type ListFetchMsg = (ManagerKind, u64, Result<Vec<Package>, String>);
type InfoFetchMsg = (ManagerKind, String, Result<PackageDetails, String>);
type SimFetchMsg = (u64, SimulationResult);
type LogMsg = (bool, String);

struct ActiveExecution {
    child: Child,
    rx: mpsc::Receiver<LogMsg>,
    stdout_thread: Option<thread::JoinHandle<()>>,
    stderr_thread: Option<thread::JoinHandle<()>>,
}

struct Workers {
    list_tx: mpsc::Sender<ListFetchMsg>,
    list_rx: mpsc::Receiver<ListFetchMsg>,
    info_tx: mpsc::Sender<InfoFetchMsg>,
    info_rx: mpsc::Receiver<InfoFetchMsg>,
    sim_tx: mpsc::Sender<SimFetchMsg>,
    sim_rx: mpsc::Receiver<SimFetchMsg>,
}

impl Workers {
    fn new() -> Self {
        let (list_tx, list_rx) = mpsc::channel();
        let (info_tx, info_rx) = mpsc::channel();
        let (sim_tx, sim_rx) = mpsc::channel();
        Self {
            list_tx,
            list_rx,
            info_tx,
            info_rx,
            sim_tx,
            sim_rx,
        }
    }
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

fn main() -> Result<(), Box<dyn Error>> {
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

    let mut app = App::new(managers::detect_available_managers());
    let res = run_app(&mut terminal, &mut app);

    drop(terminal);
    drop(_guard);

    if let Err(err) = res {
        eprintln!("Error: {err:?}");
    }
    Ok(())
}

fn trigger_list_load(app: &mut App, workers: &Workers) {
    let Some(kind) = app.active_kind() else {
        return;
    };
    app.load_gen = app.load_gen.wrapping_add(1);
    app.loading_packages = true;
    app.list_error = None;
    let generation = app.load_gen;
    let tx = workers.list_tx.clone();

    thread::spawn(move || {
        let res = kind.build().list_packages().map_err(|e| e.to_string());
        let _ = tx.send((kind, generation, res));
    });
}

fn trigger_simulation(app: &App, workers: &Workers) {
    let Some(kind) = app.active_kind() else {
        return;
    };
    let pkgs = app.selected_for_removal.clone();
    let generation = app.sim_gen;
    let tx = workers.sim_tx.clone();

    thread::spawn(move || {
        let res = kind.build().simulate_remove(&pkgs);
        let _ = tx.send((generation, res));
    });
}

fn run_app<B: Backend + io::Write>(terminal: &mut Terminal<B>, app: &mut App) -> io::Result<()> {
    let workers = Workers::new();
    let mut active_exec: Option<ActiveExecution> = None;

    // Kick off initial async package list fetch so frame 1 renders immediately
    trigger_list_load(app, &workers);

    loop {
        app.tick = app.tick.wrapping_add(1);
        app.clear_expired_status();

        // 1. Drain completed package list fetches
        while let Ok((kind, generation, result)) = workers.list_rx.try_recv() {
            app.apply_loaded_packages(kind, generation, result);
        }

        // 2. Drain completed background package info lookups
        while let Ok((kind, pkg_id, result)) = workers.info_rx.try_recv() {
            if app.info_in_flight.as_ref() == Some(&(kind, pkg_id.clone())) {
                app.info_in_flight = None;
            }
            if let Some(cache) = app.caches.get_mut(&kind) {
                cache.details_cache.insert(pkg_id, result);
            }
        }

        // 3. Drain completed dry-run simulation results
        while let Ok((generation, result)) = workers.sim_rx.try_recv() {
            if generation == app.sim_gen && app.input_mode == InputMode::Confirm {
                app.confirm.simulation = SimStatus::Done(result);
            }
        }

        // 4. Trigger debounced package info fetch if needed
        if matches!(app.input_mode, InputMode::Normal | InputMode::Search) {
            if let Some((pkg_id, scheduled_at)) = app.pending_info_fetch.clone() {
                if scheduled_at.elapsed() >= Duration::from_millis(65)
                    && app.info_in_flight.is_none()
                {
                    app.pending_info_fetch = None;
                    if let (Some(kind), Some(cache)) = (app.active_kind(), app.active_cache()) {
                        if !cache.details_cache.contains_key(&pkg_id) {
                            let tx = workers.info_tx.clone();
                            app.info_in_flight = Some((kind, pkg_id.clone()));
                            thread::spawn(move || {
                                let res = kind
                                    .build()
                                    .package_info(&pkg_id)
                                    .map_err(|e| e.to_string());
                                let _ = tx.send((kind, pkg_id, res));
                            });
                        }
                    }
                }
            }
        }

        // 5. Poll active uninstall process output
        if let Some(exec) = active_exec.as_mut() {
            while let Ok((is_cr, line)) = exec.rx.try_recv() {
                app.push_log_line(line, is_cr);
            }

            match exec.child.try_wait() {
                Ok(Some(status)) => {
                    if let Some(h) = exec.stdout_thread.take() {
                        let _ = h.join();
                    }
                    if let Some(h) = exec.stderr_thread.take() {
                        let _ = h.join();
                    }
                    while let Ok((is_cr, line)) = exec.rx.try_recv() {
                        app.push_log_line(line, is_cr);
                    }

                    app.execution_success = Some(status.success());
                    app.execution_finished_elapsed =
                        app.execution_started_at.map(|t| t.elapsed());
                    app.interrupt_armed_at = None;
                    app.push_log_line(String::new(), false);
                    app.push_log_line(format!("[Process finished: {status}]"), false);
                    app.input_mode = InputMode::Done;
                    active_exec = None;
                }
                Ok(None) => {}
                Err(err) => {
                    app.execution_success = Some(false);
                    app.execution_finished_elapsed =
                        app.execution_started_at.map(|t| t.elapsed());
                    app.interrupt_armed_at = None;
                    app.push_log_line(format!("ERROR waiting for process: {err}"), false);
                    app.input_mode = InputMode::Done;
                    active_exec = None;
                }
            }
        }

        terminal.draw(|f| ui::ui(f, app))?;

        let is_animating = active_exec.is_some()
            || app.loading_packages
            || matches!(app.confirm.simulation, SimStatus::Running);
        let poll_ms = if is_animating { 40 } else { 50 };
        if !event::poll(Duration::from_millis(poll_ms))? {
            continue;
        }

        match event::read()? {
            Event::Key(key) => {
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)
                {
                    if let Some(exec) = active_exec.as_mut() {
                        if let Some(armed) = app.interrupt_armed_at {
                            if armed.elapsed() < Duration::from_secs(3) {
                                send_sigint(&mut exec.child);
                                app.push_log_line(
                                    "[Sent SIGINT to running process]".to_string(),
                                    false,
                                );
                                app.interrupt_armed_at = None;
                                continue;
                            }
                        }
                        app.interrupt_armed_at = Some(Instant::now());
                        continue;
                    }
                    return Ok(());
                }

                if handle_key_event(terminal, app, key, &workers, &mut active_exec)? {
                    return Ok(());
                }
            }
            Event::Mouse(mouse) => {
                handle_mouse_event(app, mouse, &workers);
            }
            Event::Resize(_, _) => {}
            _ => {}
        }
    }
}

fn send_sigint(child: &mut Child) {
    let pid = child.id().to_string();
    let sent = Command::new("kill")
        .args(["-INT", &pid])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !sent {
        let _ = child.kill();
    }
}

fn handle_key_event<B: Backend + io::Write>(
    terminal: &mut Terminal<B>,
    app: &mut App,
    key: KeyEvent,
    workers: &Workers,
    active_exec: &mut Option<ActiveExecution>,
) -> io::Result<bool> {
    match app.input_mode {
        InputMode::Normal => match key.code {
            KeyCode::Char('q') | KeyCode::Char('Q') => return Ok(true),
            KeyCode::Down | KeyCode::Char('j') => app.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => app.move_by(-1),
            KeyCode::PageDown => app.move_by(10),
            KeyCode::PageUp => app.move_by(-10),
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => app.move_by(10),
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => app.move_by(-10),
            KeyCode::Home | KeyCode::Char('g') => app.select_first(),
            KeyCode::End | KeyCode::Char('G') => app.select_last(),
            KeyCode::Char('/') | KeyCode::Char('s') | KeyCode::Char('S') => {
                app.input_mode = InputMode::Search;
            }
            KeyCode::Esc => {
                if !app.search_query.is_empty() {
                    app.search_query.clear();
                    app.update_filter();
                    app.set_status("Search filter cleared", StatusKind::Info);
                } else {
                    app.clear_selections();
                }
            }
            KeyCode::Char(' ') => app.toggle_current_selection(),
            KeyCode::Char('a') | KeyCode::Char('A') => app.toggle_select_all_filtered(),
            KeyCode::Char('c') | KeyCode::Char('C') => app.clear_selections(),
            KeyCode::Char('r') | KeyCode::Char('R') => {
                trigger_list_load(app, workers);
                app.set_status("Refreshing package list...", StatusKind::Info);
            }
            KeyCode::Tab => {
                if app.next_manager() {
                    trigger_list_load(app, workers);
                }
            }
            KeyCode::BackTab => {
                if app.prev_manager() {
                    trigger_list_load(app, workers);
                }
            }
            KeyCode::Char(d) if d.is_ascii_digit() && d != '0' => {
                let idx = (d as usize) - ('1' as usize);
                if app.switch_manager(idx) {
                    trigger_list_load(app, workers);
                }
            }
            KeyCode::Char('?') | KeyCode::F(1) => {
                app.input_mode = InputMode::Help;
            }
            KeyCode::Enter => {
                if app.selected_for_removal.is_empty() {
                    app.set_status(
                        "Mark at least one package with [Space] first",
                        StatusKind::Warning,
                    );
                } else if app.prepare_confirm() {
                    trigger_simulation(app, workers);
                }
            }
            _ => {}
        },
        InputMode::Search => match key.code {
            KeyCode::Enter => {
                app.input_mode = InputMode::Normal;
            }
            KeyCode::Esc => {
                app.search_query.clear();
                app.update_filter();
                app.input_mode = InputMode::Normal;
            }
            KeyCode::Down => app.move_by(1),
            KeyCode::Up => app.move_by(-1),
            KeyCode::Backspace => {
                app.search_query.pop();
                app.update_filter();
            }
            KeyCode::Char(c) => {
                app.search_query.push(c);
                app.update_filter();
            }
            _ => {}
        },
        InputMode::Confirm => {
            if app.confirm.has_critical {
                match key.code {
                    KeyCode::Esc => {
                        app.input_mode = InputMode::Normal;
                        app.confirm.typed_confirm.clear();
                    }
                    KeyCode::Backspace => {
                        app.confirm.typed_confirm.pop();
                    }
                    KeyCode::Enter => {
                        if app.can_confirm_removal() {
                            start_uninstall(terminal, app, active_exec)?;
                        }
                    }
                    KeyCode::Char(c) if c.is_ascii_alphabetic() && app.confirm.typed_confirm.len() < 8 => {
                        app.confirm.typed_confirm.push(c.to_ascii_uppercase());
                    }
                    _ => {}
                }
            } else {
                match key.code {
                    KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                        app.input_mode = InputMode::Normal;
                    }
                    KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
                        if app.can_confirm_removal() {
                            start_uninstall(terminal, app, active_exec)?;
                        }
                    }
                    _ => {}
                }
            }
        }
        InputMode::Executing => {
            handle_log_scroll_key(app, key.code);
        }
        InputMode::Done => match key.code {
            KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q') => {
                let was_ok = app.execution_success == Some(true);
                app.input_mode = InputMode::Normal;
                app.logs.clear();
                app.log_last_ephemeral = false;
                app.log_scroll = 0;
                app.log_auto_scroll = true;
                app.execution_started_at = None;
                app.execution_finished_elapsed = None;
                app.execution_success = None;
                app.interrupt_armed_at = None;
                if was_ok {
                    app.selected_for_removal.clear();
                    app.set_status("Uninstall completed — refreshing...", StatusKind::Success);
                } else {
                    app.set_status("Uninstall failed — see output", StatusKind::Error);
                }
                trigger_list_load(app, workers);
            }
            _ => handle_log_scroll_key(app, key.code),
        },
        InputMode::Help => match key.code {
            KeyCode::Esc
            | KeyCode::Enter
            | KeyCode::Char('?')
            | KeyCode::Char('q')
            | KeyCode::F(1) => {
                app.input_mode = InputMode::Normal;
            }
            _ => {}
        },
    }

    Ok(false)
}

fn handle_log_scroll_key(app: &mut App, code: KeyCode) {
    match code {
        KeyCode::Up | KeyCode::Char('k') => {
            app.log_auto_scroll = false;
            app.log_scroll = app.log_scroll.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.log_auto_scroll = false;
            app.log_scroll = app.log_scroll.saturating_add(1);
        }
        KeyCode::PageUp => {
            app.log_auto_scroll = false;
            app.log_scroll = app.log_scroll.saturating_sub(10);
        }
        KeyCode::PageDown => {
            app.log_auto_scroll = false;
            app.log_scroll = app.log_scroll.saturating_add(10);
        }
        KeyCode::Home | KeyCode::Char('g') => {
            app.log_auto_scroll = false;
            app.log_scroll = 0;
        }
        KeyCode::End | KeyCode::Char('G') => {
            app.log_auto_scroll = true;
        }
        _ => {}
    }
}

fn handle_mouse_event(app: &mut App, mouse: MouseEvent, workers: &Workers) {
    match app.input_mode {
        InputMode::Normal | InputMode::Search => match mouse.kind {
            MouseEventKind::ScrollUp => app.move_by(-3),
            MouseEventKind::ScrollDown => app.move_by(3),
            MouseEventKind::Down(MouseButton::Left) if app.input_mode == InputMode::Normal => {
                let col = mouse.column;
                let row = mouse.row;

                for &(idx, rect) in &app.tab_areas.clone() {
                    if rect_contains(rect, col, row) {
                        if app.switch_manager(idx) {
                            trigger_list_load(app, workers);
                        }
                        return;
                    }
                }

                if rect_contains(app.list_area, col, row) {
                    let visible_row = (row - app.list_area.y) as usize;
                    app.select_row(visible_row);
                }
            }
            _ => {}
        },
        InputMode::Executing | InputMode::Done => match mouse.kind {
            MouseEventKind::ScrollUp => {
                app.log_auto_scroll = false;
                app.log_scroll = app.log_scroll.saturating_sub(3);
            }
            MouseEventKind::ScrollDown => {
                app.log_auto_scroll = false;
                app.log_scroll = app.log_scroll.saturating_add(3);
            }
            _ => {}
        },
        _ => {}
    }
}

fn rect_contains(rect: ratatui::layout::Rect, col: u16, row: u16) -> bool {
    col >= rect.x && col < rect.right() && row >= rect.y && row < rect.bottom()
}

fn start_uninstall<B: Backend + io::Write>(
    terminal: &mut Terminal<B>,
    app: &mut App,
    active_exec: &mut Option<ActiveExecution>,
) -> io::Result<()> {
    let Some(mgr) = app.active_manager() else {
        app.input_mode = InputMode::Normal;
        return Ok(());
    };

    if let Err(bad) = safety::validate_package_ids(&app.selected_for_removal) {
        app.input_mode = InputMode::Normal;
        app.set_status(
            format!("Blocked invalid package ID(s): {}", bad.join(", ")),
            StatusKind::Error,
        );
        return Ok(());
    }

    let requires_sudo = mgr.requires_sudo();
    let cmd_preview = mgr.describe_remove_command(&app.selected_for_removal);

    if requires_sudo && !is_running_as_root() {
        let cached = Command::new("sudo")
            .args(["-n", "true"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        if !cached {
            disable_raw_mode()?;
            execute!(
                terminal.backend_mut(),
                LeaveAlternateScreen,
                DisableMouseCapture
            )?;
            terminal.show_cursor()?;

            println!("\nAuthentication required to run:\n  {cmd_preview}\n");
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
                app.input_mode = InputMode::Normal;
                app.set_status("Sudo authentication failed or cancelled", StatusKind::Error);
                return Ok(());
            }
        }
    }

    let Some(mgr) = app.active_manager() else {
        app.input_mode = InputMode::Normal;
        return Ok(());
    };

    let mut cmd = mgr.build_remove_command(&app.selected_for_removal);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    app.execution_command = cmd_preview;
    app.logs.clear();
    app.log_last_ephemeral = false;
    app.log_scroll = 0;
    app.log_auto_scroll = true;
    app.execution_started_at = Some(Instant::now());
    app.execution_finished_elapsed = None;
    app.execution_success = None;
    app.interrupt_armed_at = None;

    match cmd.spawn() {
        Ok(mut child) => {
            let (tx, rx) = mpsc::channel();
            let stdout_thread = child.stdout.take().map(|out| spawn_reader(out, tx.clone()));
            let stderr_thread = child.stderr.take().map(|err| spawn_reader(err, tx));

            app.input_mode = InputMode::Executing;
            *active_exec = Some(ActiveExecution {
                child,
                rx,
                stdout_thread,
                stderr_thread,
            });
        }
        Err(err) => {
            app.push_log_line(format!("ERROR: Failed to launch command: {err}"), false);
            app.execution_success = Some(false);
            app.execution_finished_elapsed = Some(Duration::ZERO);
            app.input_mode = InputMode::Done;
        }
    }

    Ok(())
}

fn is_running_as_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
        .unwrap_or(false)
}

fn spawn_reader<R: Read + Send + 'static>(
    mut reader: R,
    tx: mpsc::Sender<LogMsg>,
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
                            let _ = tx.send((false, text));
                            line_buf.clear();
                            last_was_cr = false;
                        } else if b == b'\r' {
                            if !line_buf.is_empty() {
                                let text = strip_ansi(&String::from_utf8_lossy(&line_buf));
                                let _ = tx.send((true, text));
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
            let _ = tx.send((last_was_cr, text));
        }
    })
}

fn strip_ansi(input: &str) -> String {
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
