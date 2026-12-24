use crate::tui::state::{ScreenMode, ToastKind, UiState};
use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use uninstaller::engine::models::FilterPreset;

/// Commands emitted by the TUI input layer for the async controller in `tui/mod.rs`.
pub enum UiAction {
    None,
    Quit,
    ReloadActiveBackend,
    BuildRemovalPlan,
    ExecuteConfirmedPlan,
    InterruptExecution,
}

pub fn handle_key(ui: &mut UiState, key: KeyEvent) -> UiAction {
    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
        if ui.screen == ScreenMode::Executing {
            return UiAction::InterruptExecution;
        }
        return UiAction::Quit;
    }

    match ui.screen {
        ScreenMode::Normal => handle_normal_key(ui, key),
        ScreenMode::Search => handle_search_key(ui, key),
        ScreenMode::Confirm => handle_confirm_key(ui, key),
        ScreenMode::Executing => {
            handle_log_scroll(ui, key.code);
            UiAction::None
        }
        ScreenMode::Done => handle_done_key(ui, key.code),
        ScreenMode::History => handle_history_key(ui, key.code),
        ScreenMode::Help => {
            if matches!(
                key.code,
                KeyCode::Esc
                    | KeyCode::Enter
                    | KeyCode::Char('?')
                    | KeyCode::Char('q')
                    | KeyCode::F(1)
            ) {
                ui.screen = ScreenMode::Normal;
            }
            UiAction::None
        }
    }
}

fn handle_normal_key(ui: &mut UiState, key: KeyEvent) -> UiAction {
    match key.code {
        KeyCode::Char('q') | KeyCode::Char('Q') => return UiAction::Quit,
        KeyCode::Down | KeyCode::Char('j') => ui.move_by(1),
        KeyCode::Up | KeyCode::Char('k') => ui.move_by(-1),
        KeyCode::PageDown => ui.move_by(10),
        KeyCode::PageUp => ui.move_by(-10),
        KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => ui.move_by(10),
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => ui.move_by(-10),
        KeyCode::Home | KeyCode::Char('g') => ui.select_first(),
        KeyCode::End | KeyCode::Char('G') => ui.select_last(),
        KeyCode::Char('/') | KeyCode::Char('s') => {
            ui.screen = ScreenMode::Search;
        }
        KeyCode::Char('S') => ui.cycle_sort(),
        KeyCode::Char('f') | KeyCode::Char('F') => {
            let next = ui.filter_preset.next();
            ui.set_preset(next);
            ui.set_toast(format!("Filter: {}", next.label()), ToastKind::Info);
        }
        KeyCode::Char('o') | KeyCode::Char('O') => {
            let target = if ui.filter_preset == FilterPreset::Orphans {
                FilterPreset::All
            } else {
                FilterPreset::Orphans
            };
            ui.set_preset(target);
            ui.set_toast(format!("Filter: {}", target.label()), ToastKind::Info);
        }
        KeyCode::Char('i') | KeyCode::Char('I') => {
            ui.inspector_tab = ui.inspector_tab.toggle();
        }
        KeyCode::Char('H') | KeyCode::Char('h') => {
            ui.history_entries = ui.engine.load_history(100);
            ui.history_scroll = 0;
            ui.screen = ScreenMode::History;
        }
        KeyCode::Esc => {
            if !ui.search_query.is_empty() {
                ui.search_query.clear();
                ui.recompute_view();
                ui.set_toast("Search cleared", ToastKind::Info);
            } else if ui.filter_preset != FilterPreset::All {
                ui.set_preset(FilterPreset::All);
                ui.set_toast("Filter reset to All", ToastKind::Info);
            } else {
                ui.clear_queue();
            }
        }
        KeyCode::Char(' ') => ui.toggle_current_queue(),
        KeyCode::Char('a') | KeyCode::Char('A') => ui.toggle_queue_all_visible(),
        KeyCode::Char('c') | KeyCode::Char('C') => ui.clear_queue(),
        KeyCode::Char('r') | KeyCode::Char('R') => {
            ui.set_toast("Refreshing package catalog...", ToastKind::Info);
            return UiAction::ReloadActiveBackend;
        }
        KeyCode::Tab => {
            if ui.next_backend() {
                return UiAction::ReloadActiveBackend;
            }
        }
        KeyCode::BackTab => {
            if ui.prev_backend() {
                return UiAction::ReloadActiveBackend;
            }
        }
        KeyCode::Char(d) if d.is_ascii_digit() && d != '0' => {
            let idx = (d as usize) - ('1' as usize);
            if ui.switch_backend(idx) {
                return UiAction::ReloadActiveBackend;
            }
        }
        KeyCode::Char('?') | KeyCode::F(1) => {
            ui.screen = ScreenMode::Help;
        }
        KeyCode::Enter => {
            if ui.queued_ids.is_empty() {
                ui.set_toast(
                    "Mark at least one package with [Space] first",
                    ToastKind::Warning,
                );
            } else if ui.open_confirm() {
                return UiAction::BuildRemovalPlan;
            }
        }
        _ => {}
    }
    UiAction::None
}

fn handle_search_key(ui: &mut UiState, key: KeyEvent) -> UiAction {
    match key.code {
        KeyCode::Enter => ui.screen = ScreenMode::Normal,
        KeyCode::Esc => {
            ui.search_query.clear();
            ui.recompute_view();
            ui.screen = ScreenMode::Normal;
        }
        KeyCode::Down => ui.move_by(1),
        KeyCode::Up => ui.move_by(-1),
        KeyCode::Backspace => {
            ui.search_query.pop();
            ui.recompute_view();
        }
        KeyCode::Char(c) => {
            ui.search_query.push(c);
            ui.recompute_view();
        }
        _ => {}
    }
    UiAction::None
}

fn handle_confirm_key(ui: &mut UiState, key: KeyEvent) -> UiAction {
    let has_critical = ui
        .confirm
        .plan
        .as_ref()
        .map(|p| p.has_critical())
        .unwrap_or(false);

    match key.code {
        KeyCode::Esc => {
            ui.screen = ScreenMode::Normal;
            ui.confirm.typed_confirm.clear();
            return UiAction::None;
        }
        KeyCode::Left => {
            if ui.shift_confirm_mode(-1) {
                return UiAction::BuildRemovalPlan;
            }
            return UiAction::None;
        }
        KeyCode::Right => {
            if ui.shift_confirm_mode(1) {
                return UiAction::BuildRemovalPlan;
            }
            return UiAction::None;
        }
        KeyCode::Up => {
            if let Some(plan) = &ui.confirm.plan {
                if !plan.leftovers.is_empty() {
                    if ui.confirm.leftover_cursor == 0 {
                        ui.confirm.leftover_cursor = plan.leftovers.len() - 1;
                    } else {
                        ui.confirm.leftover_cursor -= 1;
                    }
                }
            }
            return UiAction::None;
        }
        KeyCode::Down => {
            if let Some(plan) = &ui.confirm.plan {
                if !plan.leftovers.is_empty() {
                    ui.confirm.leftover_cursor =
                        (ui.confirm.leftover_cursor + 1) % plan.leftovers.len();
                }
            }
            return UiAction::None;
        }
        KeyCode::Char(' ') => {
            if let Some(plan) = ui.confirm.plan.as_mut() {
                if let Some(item) = plan.leftovers.get_mut(ui.confirm.leftover_cursor) {
                    item.selected = !item.selected;
                }
            }
            return UiAction::None;
        }
        _ => {}
    }

    if has_critical {
        match key.code {
            KeyCode::Backspace => {
                ui.confirm.typed_confirm.pop();
            }
            KeyCode::Enter => {
                if ui.can_execute_confirm() {
                    return UiAction::ExecuteConfirmedPlan;
                }
            }
            KeyCode::Char(c)
                if c.is_ascii_alphabetic() && ui.confirm.typed_confirm.len() < 8 =>
            {
                ui.confirm.typed_confirm.push(c.to_ascii_uppercase());
            }
            _ => {}
        }
    } else {
        match key.code {
            KeyCode::Char('n') | KeyCode::Char('N') => {
                ui.screen = ScreenMode::Normal;
            }
            KeyCode::Char('l') | KeyCode::Char('L') => {
                if let Some(plan) = ui.confirm.plan.as_mut() {
                    let all_on = plan.leftovers.iter().all(|l| l.selected);
                    for item in &mut plan.leftovers {
                        item.selected = !all_on;
                    }
                }
            }
            KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
                if ui.can_execute_confirm() {
                    return UiAction::ExecuteConfirmedPlan;
                }
            }
            _ => {}
        }
    }

    UiAction::None
}

fn handle_done_key(ui: &mut UiState, code: KeyCode) -> UiAction {
    match code {
        KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q') => {
            let was_ok = ui
                .exec
                .summary
                .as_ref()
                .map(|s| s.success)
                .unwrap_or(false);
            ui.screen = ScreenMode::Normal;
            ui.exec = Default::default();
            if was_ok {
                ui.queued_ids.clear();
                ui.set_toast("Removal finished — refreshing catalog...", ToastKind::Success);
            } else {
                ui.set_toast("Removal failed — check logs", ToastKind::Error);
            }
            return UiAction::ReloadActiveBackend;
        }
        _ => handle_log_scroll(ui, code),
    }
    UiAction::None
}

fn handle_history_key(ui: &mut UiState, code: KeyCode) -> UiAction {
    match code {
        KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('H') | KeyCode::Char('h') => {
            ui.screen = ScreenMode::Normal;
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.history_scroll = ui.history_scroll.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            ui.history_scroll = ui.history_scroll.saturating_add(1);
        }
        KeyCode::PageUp => {
            ui.history_scroll = ui.history_scroll.saturating_sub(10);
        }
        KeyCode::PageDown => {
            ui.history_scroll = ui.history_scroll.saturating_add(10);
        }
        _ => {}
    }
    UiAction::None
}

fn handle_log_scroll(ui: &mut UiState, code: KeyCode) {
    match code {
        KeyCode::Up | KeyCode::Char('k') => {
            ui.exec.auto_scroll = false;
            ui.exec.scroll = ui.exec.scroll.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            ui.exec.auto_scroll = false;
            ui.exec.scroll = ui.exec.scroll.saturating_add(1);
        }
        KeyCode::PageUp => {
            ui.exec.auto_scroll = false;
            ui.exec.scroll = ui.exec.scroll.saturating_sub(10);
        }
        KeyCode::PageDown => {
            ui.exec.auto_scroll = false;
            ui.exec.scroll = ui.exec.scroll.saturating_add(10);
        }
        KeyCode::Home | KeyCode::Char('g') => {
            ui.exec.auto_scroll = false;
            ui.exec.scroll = 0;
        }
        KeyCode::End | KeyCode::Char('G') => {
            ui.exec.auto_scroll = true;
        }
        _ => {}
    }
}

pub fn handle_mouse(ui: &mut UiState, mouse: MouseEvent) -> UiAction {
    match ui.screen {
        ScreenMode::Normal | ScreenMode::Search => match mouse.kind {
            MouseEventKind::ScrollUp => ui.move_by(-3),
            MouseEventKind::ScrollDown => ui.move_by(3),
            MouseEventKind::Down(MouseButton::Left) if ui.screen == ScreenMode::Normal => {
                let col = mouse.column;
                let row = mouse.row;

                for &(idx, rect) in &ui.tab_areas.clone() {
                    if rect_contains(rect, col, row) {
                        if ui.switch_backend(idx) {
                            return UiAction::ReloadActiveBackend;
                        }
                        return UiAction::None;
                    }
                }

                for &(preset, rect) in &ui.preset_areas.clone() {
                    if rect_contains(rect, col, row) {
                        ui.set_preset(preset);
                        return UiAction::None;
                    }
                }

                if rect_contains(ui.list_area, col, row) {
                    let visible_row = (row - ui.list_area.y) as usize;
                    ui.select_row(visible_row);
                }
            }
            _ => {}
        },
        ScreenMode::Executing | ScreenMode::Done => match mouse.kind {
            MouseEventKind::ScrollUp => {
                ui.exec.auto_scroll = false;
                ui.exec.scroll = ui.exec.scroll.saturating_sub(3);
            }
            MouseEventKind::ScrollDown => {
                ui.exec.auto_scroll = false;
                ui.exec.scroll = ui.exec.scroll.saturating_add(3);
            }
            _ => {}
        },
        ScreenMode::History => match mouse.kind {
            MouseEventKind::ScrollUp => {
                ui.history_scroll = ui.history_scroll.saturating_sub(3);
            }
            MouseEventKind::ScrollDown => {
                ui.history_scroll = ui.history_scroll.saturating_add(3);
            }
            _ => {}
        },
        _ => {}
    }
    UiAction::None
}

fn rect_contains(rect: Rect, col: u16, row: u16) -> bool {
    col >= rect.x && col < rect.right() && row >= rect.y && row < rect.bottom()
}
