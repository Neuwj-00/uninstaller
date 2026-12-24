use crate::tui::state::{ScreenMode, UiState};
use crate::tui::theme::*;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
        ScrollbarState, Wrap,
    },
    Frame,
};
use uninstaller::engine::models::{format_bytes, ExecutionPhase};

pub fn render(f: &mut Frame, ui: &mut UiState, screen: Rect) {
    let width = ((screen.width as u32 * 86) / 100) as u16;
    let height = ((screen.height as u32 * 84) / 100) as u16;
    let modal = centered_rect_fixed(
        width.max(48).min(screen.width.saturating_sub(2)),
        height.max(15).min(screen.height.saturating_sub(2)),
        screen,
    );

    f.render_widget(Clear, modal);

    let elapsed = ui
        .exec
        .summary
        .as_ref()
        .map(|s| s.elapsed.as_secs())
        .or_else(|| ui.exec.started_at.map(|t| t.elapsed().as_secs()))
        .unwrap_or(0);

    let (border_color, title_text) = match ui.screen {
        ScreenMode::Executing => {
            let spinner = SPINNER_FRAMES[ui.tick % SPINNER_FRAMES.len()];
            (
                ACCENT,
                format!(
                    " {spinner} Uninstalling {} package(s)... ({elapsed}s) ",
                    ui.exec.package_count
                ),
            )
        }
        ScreenMode::Done => {
            if let Some(sum) = &ui.exec.summary {
                if sum.success {
                    (
                        SUCCESS,
                        format!(
                            " ✓ Completed · {} pkg(s) · Freed {} ({elapsed}s) ",
                            sum.removed_count,
                            format_bytes(sum.freed_bytes)
                        ),
                    )
                } else {
                    (DANGER, format!(" ✕ Uninstall failed ({elapsed}s) "))
                }
            } else {
                (MUTED, " Finished ".to_string())
            }
        }
        _ => (MUTED, " Output ".to_string()),
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            title_text,
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::horizontal(1));

    let inner = block.inner(modal);
    f.render_widget(block, modal);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(inner);

    // 1. Phase Stepper
    let phase_line = render_phase_stepper(ui.exec.phase, ui.exec.summary.as_ref().map(|s| s.success));
    f.render_widget(Paragraph::new(phase_line), chunks[0]);

    // 2. Command line
    let cmd_line = Paragraph::new(Line::from(vec![
        Span::styled(
            "$ ",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(ui.exec.command.clone(), Style::default().fg(SUBTLE)),
    ]))
    .wrap(Wrap { trim: false });
    f.render_widget(cmd_line, chunks[1]);

    // 3. Scrollable log output
    let log_area = Rect {
        width: chunks[2].width.saturating_sub(1),
        ..chunks[2]
    };

    let wrap_width = log_area.width.max(1) as usize;
    let total_wrapped: usize = ui
        .exec
        .logs
        .iter()
        .map(|l| {
            let len = l.chars().count();
            if len == 0 {
                1
            } else {
                len.div_ceil(wrap_width)
            }
        })
        .sum();

    let view_height = log_area.height as usize;
    let max_scroll = total_wrapped.saturating_sub(view_height) as u16;
    if ui.exec.auto_scroll {
        ui.exec.scroll = max_scroll;
    } else {
        ui.exec.scroll = ui.exec.scroll.min(max_scroll);
    }

    let ok_flag = ui.exec.summary.as_ref().map(|s| s.success);
    let log_lines: Vec<Line> = ui
        .exec
        .logs
        .iter()
        .map(|l| {
            let style = if l.starts_with("ERROR") || l.contains("✕") || l.contains("failed") {
                Style::default().fg(DANGER)
            } else if l.contains("✓") {
                Style::default().fg(SUCCESS)
            } else if l.starts_with('[') {
                Style::default()
                    .fg(match ok_flag {
                        Some(true) => SUCCESS,
                        Some(false) => DANGER,
                        None => ACCENT,
                    })
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Reset)
            };
            Line::from(Span::styled(l.clone(), style))
        })
        .collect();

    let log_para = Paragraph::new(log_lines)
        .wrap(Wrap { trim: false })
        .scroll((ui.exec.scroll, 0));
    f.render_widget(log_para, log_area);

    if total_wrapped > view_height {
        let mut sb_state = ScrollbarState::new(total_wrapped).position(ui.exec.scroll as usize);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .track_style(Style::default().fg(MUTED))
            .thumb_symbol("█")
            .thumb_style(Style::default().fg(SUBTLE));
        f.render_stateful_widget(scrollbar, chunks[2], &mut sb_state);
    }

    // 4. Footer
    let footer_line = if ui.screen == ScreenMode::Done {
        Line::from(vec![
            Span::styled(
                "Enter / Esc",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" Return & Refresh  ·  ", Style::default().fg(SUBTLE)),
            Span::styled(
                "↑↓ / PgUp / PgDn",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" Scroll  ·  ", Style::default().fg(SUBTLE)),
            Span::styled("H", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::styled(" History saved", Style::default().fg(MUTED)),
        ])
    } else if ui.exec.interrupt_armed_at.is_some() {
        Line::from(Span::styled(
            "⚠ Press Ctrl+C again within 3s to send SIGINT (may leave DB locked!)",
            Style::default().fg(WARNING).add_modifier(Modifier::BOLD),
        ))
    } else {
        Line::from(vec![
            Span::styled("Executing transaction...  ·  ", Style::default().fg(SUBTLE)),
            Span::styled(
                "↑↓ / PgUp / PgDn",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" Scroll logs", Style::default().fg(SUBTLE)),
        ])
    };
    f.render_widget(Paragraph::new(footer_line), chunks[3]);
}

fn render_phase_stepper(phase: ExecutionPhase, success: Option<bool>) -> Line<'static> {
    let step_idx = match phase {
        ExecutionPhase::RemovingPackages => 0,
        ExecutionPhase::CleaningLeftovers => 1,
        ExecutionPhase::RecordingHistory => 2,
        ExecutionPhase::Completed => 3,
    };

    let step = |idx: usize, label: &'static str| -> Span<'static> {
        if step_idx > idx {
            let color = if success == Some(false) && idx == 0 {
                DANGER
            } else {
                SUCCESS
            };
            Span::styled(format!("✓ {label}"), Style::default().fg(color))
        } else if step_idx == idx {
            Span::styled(
                format!("● {label}"),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(format!("○ {label}"), Style::default().fg(MUTED))
        }
    };

    Line::from(vec![
        step(0, "Package Manager"),
        Span::styled("  ─▶  ", Style::default().fg(MUTED)),
        step(1, "Deep Leftover Clean"),
        Span::styled("  ─▶  ", Style::default().fg(MUTED)),
        step(2, "Audit History"),
    ])
}
