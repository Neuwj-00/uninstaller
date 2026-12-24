use crate::tui::state::UiState;
use crate::tui::theme::*;
use ratatui::{
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Padding, Paragraph},
    Frame,
};
use uninstaller::engine::models::format_bytes;

pub fn render(f: &mut Frame, ui: &mut UiState, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(MUTED))
        .padding(Padding::horizontal(1));

    let inner = block.inner(area);
    f.render_widget(block, area);

    ui.tab_areas.clear();

    let mut spans: Vec<Span> = Vec::new();
    let title_str = "◆ UNINSTALLER";
    spans.push(Span::styled(
        title_str,
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::styled("  │  ", Style::default().fg(MUTED)));

    let mut cursor_x = inner.x + title_str.chars().count() as u16 + 5;

    for (idx, desc) in ui.engine.backends().iter().enumerate() {
        let label = format!(" [{}] {} ", idx + 1, desc.name);
        let label_len = label.chars().count() as u16;
        let is_active = idx == ui.active_backend_idx;

        let tab_rect = Rect {
            x: cursor_x,
            y: inner.y,
            width: label_len.min(inner.right().saturating_sub(cursor_x)),
            height: 1,
        };
        if tab_rect.width > 0 {
            ui.tab_areas.push((idx, tab_rect));
        }

        let style = if is_active {
            Style::default()
                .bg(ACCENT)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(SUBTLE)
        };
        spans.push(Span::styled(label, style));
        spans.push(Span::raw(" "));
        cursor_x = cursor_x.saturating_add(label_len + 1);
    }

    let right_line = if !ui.queued_ids.is_empty() {
        let n = ui.queued_ids.len();
        let bytes = ui.queued_direct_bytes();
        let size_part = if bytes > 0 {
            format!(" · {}", format_bytes(bytes))
        } else {
            String::new()
        };
        Line::from(Span::styled(
            format!(" ● {n} queued{size_part} "),
            Style::default()
                .bg(DANGER_BG)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ))
    } else if ui.loading_packages {
        let sp = SPINNER_FRAMES[ui.tick % SPINNER_FRAMES.len()];
        Line::from(Span::styled(
            format!("{sp} Scanning packages..."),
            Style::default().fg(ACCENT),
        ))
    } else if let Some(cache) = ui.active_cache() {
        let mut rspans = Vec::new();
        if cache.orphan_count > 0 {
            rspans.push(Span::styled(
                format!("{} orphan ", cache.orphan_count),
                Style::default().fg(WARNING),
            ));
            rspans.push(Span::styled("· ", Style::default().fg(MUTED)));
        }
        rspans.push(Span::styled(
            format!("{} pkgs", cache.packages.len()),
            Style::default().fg(SUBTLE),
        ));
        if cache.total_bytes > 0 {
            rspans.push(Span::styled(" · ", Style::default().fg(MUTED)));
            rspans.push(Span::styled(
                format_bytes(cache.total_bytes),
                Style::default().fg(ACCENT),
            ));
        }
        Line::from(rspans)
    } else {
        Line::raw("")
    };

    let right_width = right_line.width() as u16;
    if inner.width > right_width + 2 {
        let left_area = Rect {
            width: inner.width.saturating_sub(right_width + 1),
            ..inner
        };
        let right_area = Rect {
            x: inner.right().saturating_sub(right_width),
            width: right_width,
            ..inner
        };
        f.render_widget(Paragraph::new(Line::from(spans)), left_area);
        f.render_widget(
            Paragraph::new(right_line).alignment(Alignment::Right),
            right_area,
        );
    } else {
        f.render_widget(Paragraph::new(Line::from(spans)), inner);
    }
}
