use crate::tui::state::UiState;
use crate::tui::theme::*;
use ratatui::{
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap},
    Frame,
};
use uninstaller::engine::models::format_bytes;

pub fn render(f: &mut Frame, ui: &UiState, screen: Rect) {
    let width = ((screen.width as u32 * 82) / 100) as u16;
    let height = ((screen.height as u32 * 78) / 100) as u16;
    let modal = centered_rect_fixed(
        width.max(48).min(screen.width.saturating_sub(4)),
        height.max(14).min(screen.height.saturating_sub(4)),
        screen,
    );

    f.render_widget(Clear, modal);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .title(Span::styled(
            format!(" Removal History ({}) ", ui.history_entries.len()),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::new(2, 2, 1, 1));

    let inner = block.inner(modal);
    f.render_widget(block, modal);

    if ui.history_entries.is_empty() {
        let msg = Paragraph::new(
            "No removals recorded yet.\nCompleted uninstallations are logged to ~/.local/share/uninstaller/history.tsv.",
        )
        .style(Style::default().fg(MUTED))
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true });
        f.render_widget(msg, centered_vertical(inner, 3));
        return;
    }

    let mut lines: Vec<Line> = Vec::new();
    for entry in &ui.history_entries {
        lines.push(Line::from(vec![
            Span::styled(
                entry.timestamp.clone(),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  [{} · {}]", entry.backend, entry.mode),
                Style::default().fg(ACCENT_ALT),
            ),
            Span::styled(
                format!("  Freed {}", format_bytes(entry.freed_bytes)),
                Style::default().fg(SUCCESS),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  Removed:   ", Style::default().fg(SUBTLE)),
            Span::styled(entry.packages.join(", "), Style::default().fg(Color::Reset)),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  Reinstall: ", Style::default().fg(SUBTLE)),
            Span::styled(entry.reinstall_cmd.clone(), Style::default().fg(MUTED)),
        ]));
        lines.push(Line::raw(""));
    }

    let body_area = Rect {
        height: inner.height.saturating_sub(1),
        ..inner
    };
    let footer_area = Rect {
        y: inner.bottom().saturating_sub(1),
        height: 1,
        ..inner
    };

    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((ui.history_scroll, 0)),
        body_area,
    );
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("↑↓/PgUp/PgDn", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::styled(" Scroll  ·  ", Style::default().fg(SUBTLE)),
            Span::styled("Esc / H / q", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::styled(" Close", Style::default().fg(SUBTLE)),
        ])),
        footer_area,
    );
}
