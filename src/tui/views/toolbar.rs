use crate::tui::state::{ScreenMode, UiState};
use crate::tui::theme::*;
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Padding, Paragraph},
    Frame,
};
use uninstaller::engine::models::FilterPreset;

pub fn render(f: &mut Frame, ui: &mut UiState, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Length(1)])
        .split(area);

    render_search_box(f, ui, chunks[0]);
    render_filter_bar(f, ui, chunks[1]);
}

fn render_search_box(f: &mut Frame, ui: &UiState, area: Rect) {
    let is_searching = ui.screen == ScreenMode::Search;
    let border_color = if is_searching { ACCENT } else { MUTED };

    let title = if is_searching {
        Span::styled(
            " Smart Search (fuzzy + descriptions) ",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(" Search ", Style::default().fg(SUBTLE))
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(title)
        .padding(Padding::horizontal(1));

    let inner = block.inner(area);
    f.render_widget(block, area);

    let total = ui.active_packages().len();
    let count_line = if ui.search_query.trim().is_empty() {
        Line::from(Span::styled(
            format!("{} shown", ui.matches.len()),
            Style::default().fg(SUBTLE),
        ))
    } else {
        let mut rspans = Vec::new();
        if ui.fuzzy_count > 0 {
            rspans.push(Span::styled(
                format!("~{} fuzzy ", ui.fuzzy_count),
                Style::default().fg(WARNING),
            ));
        }
        if ui.desc_count > 0 {
            rspans.push(Span::styled(
                format!("≡{} desc ", ui.desc_count),
                Style::default().fg(ACCENT_ALT),
            ));
        }
        if !rspans.is_empty() {
            rspans.push(Span::styled("· ", Style::default().fg(MUTED)));
        }
        rspans.push(Span::styled(
            format!("{} / {total}", ui.matches.len()),
            Style::default().fg(SUBTLE),
        ));
        Line::from(rspans)
    };

    let count_width = count_line.width() as u16;
    let input_width = inner.width.saturating_sub(count_width + 2);
    let input_area = Rect {
        width: input_width,
        ..inner
    };
    let count_area = Rect {
        x: inner.right().saturating_sub(count_width),
        width: count_width,
        ..inner
    };

    let mut input_spans = vec![Span::styled(
        "/ ",
        Style::default()
            .fg(if is_searching { ACCENT } else { MUTED })
            .add_modifier(Modifier::BOLD),
    )];

    if ui.search_query.is_empty() && !is_searching {
        input_spans.push(Span::styled(
            "Search by name, typo, or description (e.g. browser, friefox)...",
            Style::default().fg(MUTED),
        ));
    } else {
        let max_q = input_width.saturating_sub(4) as usize;
        input_spans.push(Span::styled(
            tail_chars(&ui.search_query, max_q),
            Style::default().fg(Color::Reset),
        ));
        if is_searching {
            input_spans.push(Span::styled("▏", Style::default().fg(ACCENT)));
        }
    }

    f.render_widget(Paragraph::new(Line::from(input_spans)), input_area);
    f.render_widget(
        Paragraph::new(count_line).alignment(Alignment::Right),
        count_area,
    );
}

fn render_filter_bar(f: &mut Frame, ui: &mut UiState, area: Rect) {
    let (all_c, exp_c, orph_c, for_c, risk_c) = ui
        .active_cache()
        .map(|c| {
            (
                c.packages.len(),
                c.explicit_count,
                c.orphan_count,
                c.foreign_count,
                c.risky_count,
            )
        })
        .unwrap_or((0, 0, 0, 0, 0));
    let queued_c = ui.queued_ids.len();

    ui.preset_areas.clear();

    let mut spans = Vec::new();
    let mut cursor_x = area.x;

    for &preset in &FilterPreset::ALL_PRESETS {
        let count_hint = match preset {
            FilterPreset::All => all_c,
            FilterPreset::Explicit => exp_c,
            FilterPreset::Orphans => orph_c,
            FilterPreset::Foreign => for_c,
            FilterPreset::Queued => queued_c,
            FilterPreset::Risky => risk_c,
        };

        let label = format!(" {}({}) ", preset.label(), count_hint);
        let w = label.chars().count() as u16;
        let is_active = ui.filter_preset == preset;

        let chip_rect = Rect {
            x: cursor_x,
            y: area.y,
            width: w.min(area.right().saturating_sub(cursor_x)),
            height: 1,
        };
        if chip_rect.width > 0 {
            ui.preset_areas.push((preset, chip_rect));
        }

        let style = if is_active {
            Style::default()
                .bg(HIGHLIGHT_BG)
                .fg(ACCENT)
                .add_modifier(Modifier::BOLD)
        } else if preset == FilterPreset::Orphans && count_hint > 0 {
            Style::default().fg(WARNING)
        } else if preset == FilterPreset::Queued && count_hint > 0 {
            Style::default().fg(DANGER)
        } else {
            Style::default().fg(MUTED)
        };

        spans.push(Span::styled(label, style));
        spans.push(Span::raw(" "));
        cursor_x = cursor_x.saturating_add(w + 1);
    }

    let sort_str = if !ui.search_query.trim().is_empty() {
        "Sort: Relevance".to_string()
    } else {
        format!(
            "Sort[S]: {} {}",
            ui.sort_field.label(),
            if ui.sort_desc { "↓" } else { "↑" }
        )
    };
    let sort_w = sort_str.chars().count() as u16;

    if area.width > sort_w + 4 {
        let left_area = Rect {
            width: area.width.saturating_sub(sort_w + 1),
            ..area
        };
        let right_area = Rect {
            x: area.right().saturating_sub(sort_w),
            width: sort_w,
            ..area
        };
        f.render_widget(Paragraph::new(Line::from(spans)), left_area);
        f.render_widget(
            Paragraph::new(Span::styled(sort_str, Style::default().fg(SUBTLE)))
                .alignment(Alignment::Right),
            right_area,
        );
    } else {
        f.render_widget(Paragraph::new(Line::from(spans)), area);
    }
}
