mod confirm_modal;
mod exec_modal;
mod header;
mod help_modal;
mod history_modal;
mod inspector;
mod package_list;
mod toolbar;

use crate::tui::state::{ScreenMode, ToastKind, UiState};
use crate::tui::theme::*;
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

pub fn draw(f: &mut Frame, ui: &mut UiState) {
    let size = f.size();
    if size.width < 24 || size.height < 12 {
        let msg = Paragraph::new("Terminal too small (min 24x12)")
            .alignment(Alignment::Center)
            .style(Style::default().fg(WARNING));
        f.render_widget(msg, size);
        return;
    }

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(7),
            Constraint::Length(1),
        ])
        .split(size);

    header::render(f, ui, outer[0]);
    render_body(f, ui, outer[1]);
    render_footer(f, ui, outer[2]);

    match ui.screen {
        ScreenMode::Confirm => confirm_modal::render(f, ui, size),
        ScreenMode::Executing | ScreenMode::Done => exec_modal::render(f, ui, size),
        ScreenMode::History => history_modal::render(f, ui, size),
        ScreenMode::Help => help_modal::render(f, size),
        ScreenMode::Normal | ScreenMode::Search => {}
    }
}

fn render_body(f: &mut Frame, ui: &mut UiState, area: Rect) {
    if area.width >= 94 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(area);

        let left_area = Rect {
            width: cols[0].width.saturating_sub(1),
            ..cols[0]
        };
        render_left_column(f, ui, left_area);
        inspector::render(f, ui, cols[1]);
    } else {
        render_left_column(f, ui, area);
    }
}

fn render_left_column(f: &mut Frame, ui: &mut UiState, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(4), Constraint::Min(5)])
        .split(area);

    toolbar::render(f, ui, chunks[0]);
    package_list::render(f, ui, chunks[1]);
}

fn render_footer(f: &mut Frame, ui: &UiState, area: Rect) {
    let hints: Vec<(&str, &str)> = match ui.screen {
        ScreenMode::Normal => vec![
            ("Space", "Mark"),
            ("/", "Search"),
            ("f/o", "Filter"),
            ("S", "Sort"),
            ("i", "Deps"),
            ("H", "History"),
            ("Enter", "Uninstall"),
            ("?", "Help"),
            ("q", "Quit"),
        ],
        ScreenMode::Search => vec![
            ("Type", "Fuzzy + desc search"),
            ("↑↓", "Navigate"),
            ("Enter", "Keep"),
            ("Esc", "Clear"),
        ],
        ScreenMode::Confirm => {
            let has_crit = ui
                .confirm
                .plan
                .as_ref()
                .map(|p| p.has_critical())
                .unwrap_or(false);
            if has_crit {
                vec![("←→", "Mode"), ("Type YES + Enter", "Confirm"), ("Esc", "Cancel")]
            } else if ui.can_execute_confirm() {
                vec![
                    ("←→", "Mode"),
                    ("↑↓/Space", "Leftovers"),
                    ("Enter/y", "Execute"),
                    ("Esc", "Cancel"),
                ]
            } else {
                vec![("←→", "Switch Mode"), ("Esc", "Cancel")]
            }
        }
        ScreenMode::Executing => vec![("↑↓/PgUp/PgDn", "Scroll logs")],
        ScreenMode::Done => vec![("↑↓/PgUp/PgDn", "Scroll"), ("Enter/Esc", "Return")],
        ScreenMode::History => vec![("↑↓/PgUp/PgDn", "Scroll"), ("Esc/H", "Close")],
        ScreenMode::Help => vec![("Esc/?/q", "Close")],
    };

    let mut left_spans: Vec<Span> = Vec::new();
    for (idx, (key, label)) in hints.iter().enumerate() {
        if idx > 0 {
            left_spans.push(Span::styled(" · ", Style::default().fg(MUTED)));
        }
        left_spans.push(Span::styled(
            *key,
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
        left_spans.push(Span::styled(
            format!(" {label}"),
            Style::default().fg(SUBTLE),
        ));
    }

    let toast_span = ui.toast.as_ref().map(|t| {
        let color = match t.kind {
            ToastKind::Info => ACCENT,
            ToastKind::Success => SUCCESS,
            ToastKind::Warning => WARNING,
            ToastKind::Error => DANGER,
        };
        Span::styled(
            t.text.clone(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        )
    });

    if let Some(ts) = toast_span {
        let tw = (ts.width() as u16).min(area.width / 2);
        let lw = area.width.saturating_sub(tw + 2);
        let left_area = Rect { width: lw, ..area };
        let right_area = Rect {
            x: area.right().saturating_sub(tw),
            width: tw,
            ..area
        };
        f.render_widget(Paragraph::new(Line::from(left_spans)), left_area);
        f.render_widget(
            Paragraph::new(Line::from(ts)).alignment(Alignment::Right),
            right_area,
        );
    } else {
        f.render_widget(Paragraph::new(Line::from(left_spans)), area);
    }
}
