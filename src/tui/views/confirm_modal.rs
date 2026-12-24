use crate::tui::state::UiState;
use crate::tui::theme::*;
use ratatui::{
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap},
    Frame,
};
use uninstaller::engine::models::{format_bytes, SimulationResult};

pub fn render(f: &mut Frame, ui: &UiState, screen: Rect) {
    let width = screen.width.saturating_sub(4).clamp(50, 84);
    let height = screen.height.saturating_sub(4).clamp(16, 30);
    let modal = centered_rect_fixed(width, height, screen);

    f.render_widget(Clear, modal);

    let (is_blocked, has_critical) = match &ui.confirm.plan {
        Some(p) => (p.is_blocked(), p.has_critical()),
        None => (false, false),
    };

    let border_color = if is_blocked || has_critical {
        DANGER
    } else if ui.confirm.loading_plan {
        ACCENT
    } else {
        WARNING
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            " Removal Planner & Deep Clean ",
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::new(2, 2, 1, 1));

    let inner = block.inner(modal);
    f.render_widget(block, modal);

    let mut lines: Vec<Line> = Vec::new();

    // 1. Removal Mode Selector pills (`← / →`)
    let mut mode_spans = vec![Span::styled("Mode [←/→]: ", Style::default().fg(SUBTLE))];
    for &m in &ui.confirm.available_modes {
        let active = m == ui.confirm.mode;
        let style = if active {
            Style::default()
                .bg(ACCENT)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(MUTED)
        };
        mode_spans.push(Span::styled(format!(" {} ", m.label()), style));
        mode_spans.push(Span::raw(" "));
    }
    lines.push(Line::from(mode_spans));
    lines.push(Line::from(Span::styled(
        format!("  {}", ui.confirm.mode.short_desc()),
        Style::default().fg(MUTED),
    )));
    lines.push(Line::raw(""));

    // 2. Plan / Dry-run Status
    if ui.confirm.loading_plan {
        let sp = SPINNER_FRAMES[ui.tick % SPINNER_FRAMES.len()];
        lines.push(Line::from(Span::styled(
            format!("{sp} Analyzing dependencies, disk impact, and leftover user data..."),
            Style::default().fg(ACCENT),
        )));
    } else if let Some(plan) = &ui.confirm.plan {
        // Target summary
        let target_preview = if plan.target_names.len() > 6 {
            format!(
                "{} (+{} more)",
                plan.target_names[..6].join(", "),
                plan.target_names.len() - 6
            )
        } else {
            plan.target_names.join(", ")
        };
        lines.push(Line::from(vec![
            Span::styled("Targets: ", Style::default().fg(SUBTLE)),
            Span::styled(
                target_preview,
                Style::default().fg(Color::Reset).add_modifier(Modifier::BOLD),
            ),
        ]));

        // Pre-check error or simulation result
        if let Some(err) = &plan.pre_check_error {
            lines.push(Line::raw(""));
            lines.push(Line::from(vec![
                Span::styled(
                    "✕ Blocked: ",
                    Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
                ),
                Span::styled(err.clone(), Style::default().fg(DANGER)),
            ]));
        } else {
            match &plan.simulation {
                SimulationResult::Verified {
                    total_packages,
                    extra_deps,
                } => {
                    let total_freed = plan
                        .total_reclaimed_bytes
                        .saturating_add(plan.selected_leftover_bytes());
                    lines.push(Line::from(vec![
                        Span::styled(
                            "✓ Verified: ",
                            Style::default().fg(SUCCESS).add_modifier(Modifier::BOLD),
                        ),
                        Span::raw(format!("{} package(s) total", total_packages.len())),
                        Span::styled("  ·  Reclaims ", Style::default().fg(SUBTLE)),
                        Span::styled(
                            format_bytes(total_freed),
                            Style::default().fg(SUCCESS).add_modifier(Modifier::BOLD),
                        ),
                    ]));

                    if !extra_deps.is_empty() {
                        let preview = if extra_deps.len() > 8 {
                            format!(
                                "{} (+{} more)",
                                extra_deps[..8].join(", "),
                                extra_deps.len() - 8
                            )
                        } else {
                            extra_deps.join(", ")
                        };
                        lines.push(Line::from(vec![
                            Span::styled("  Also removes deps: ", Style::default().fg(WARNING)),
                            Span::styled(preview, Style::default().fg(SUBTLE)),
                        ]));
                    }
                }
                SimulationResult::Blocked { reason } => {
                    let short = truncate_end(&reason.replace('\n', " "), 200);
                    lines.push(Line::from(vec![
                        Span::styled(
                            "✕ Conflict: ",
                            Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(short, Style::default().fg(DANGER)),
                    ]));
                }
                SimulationResult::NotSupported => {
                    let total_freed = plan
                        .direct_bytes
                        .saturating_add(plan.selected_leftover_bytes());
                    lines.push(Line::from(vec![
                        Span::styled("i Dry-run unavailable", Style::default().fg(SUBTLE)),
                        Span::styled("  ·  Est. reclaim ", Style::default().fg(SUBTLE)),
                        Span::styled(
                            format_bytes(total_freed),
                            Style::default().fg(SUCCESS).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                }
            }
        }

        // 3. Deep Clean Leftovers section (interactive!)
        lines.push(Line::raw(""));
        if plan.leftovers.is_empty() {
            lines.push(Line::from(Span::styled(
                "Leftovers (~/.config, ~/.cache, ~/.local): None detected",
                Style::default().fg(MUTED),
            )));
        } else {
            let sel_count = plan.leftovers.iter().filter(|l| l.selected).count();
            let sel_bytes = plan.selected_leftover_bytes();
            lines.push(Line::from(vec![
                Span::styled(
                    format!("Deep Clean Leftovers ({sel_count}/{} selected", plan.leftovers.len()),
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    if sel_bytes > 0 {
                        format!(", +{})", format_bytes(sel_bytes))
                    } else {
                        ")".to_string()
                    },
                    Style::default().fg(SUCCESS),
                ),
                Span::styled("  [↑↓ Move · Space Toggle · l All]", Style::default().fg(MUTED)),
            ]));

            let max_leftovers = 5usize;
            let start = if ui.confirm.leftover_cursor >= max_leftovers {
                ui.confirm.leftover_cursor + 1 - max_leftovers
            } else {
                0
            };

            for (offset, item) in plan
                .leftovers
                .iter()
                .skip(start)
                .take(max_leftovers)
                .enumerate()
            {
                let idx = start + offset;
                let is_cur = idx == ui.confirm.leftover_cursor;
                let check = if item.selected { "[✓]" } else { "[ ]" };
                let path_str = shorten_home(&item.path.display().to_string());
                let row_style = if is_cur {
                    Style::default().bg(HIGHLIGHT_BG).fg(Color::Reset)
                } else {
                    Style::default().fg(SUBTLE)
                };
                lines.push(Line::from(vec![
                    Span::styled(
                        if is_cur { "▸ " } else { "  " },
                        Style::default().fg(ACCENT),
                    ),
                    Span::styled(
                        format!("{check} "),
                        Style::default().fg(if item.selected { SUCCESS } else { MUTED }),
                    ),
                    Span::styled(
                        format!("[{}] ", item.kind.label()),
                        Style::default().fg(ACCENT_ALT),
                    ),
                    Span::styled(truncate_end(&path_str, 38), row_style),
                    Span::styled(
                        format!("  {}", format_bytes(item.size_bytes)),
                        Style::default().fg(MUTED),
                    ),
                ]));
            }
            if plan.leftovers.len() > start + max_leftovers {
                lines.push(Line::from(Span::styled(
                    format!(
                        "    … {} more leftover path(s)",
                        plan.leftovers.len() - (start + max_leftovers)
                    ),
                    Style::default().fg(MUTED),
                )));
            }
        }

        // 4. Critical package gate
        if plan.has_critical() {
            let crit_names: Vec<String> = plan
                .critical_packages
                .iter()
                .map(|(n, r)| format!("{n} ({r})"))
                .collect();
            lines.push(Line::raw(""));
            lines.push(Line::from(vec![
                Span::styled(
                    "⚠ CRITICAL SYSTEM PACKAGE(S): ",
                    Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
                ),
                Span::styled(crit_names.join(", "), Style::default().fg(WARNING)),
            ]));
            lines.push(Line::from(vec![
                Span::styled("Type ", Style::default().fg(SUBTLE)),
                Span::styled(
                    "YES",
                    Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
                ),
                Span::styled(" to unlock removal: ", Style::default().fg(SUBTLE)),
                Span::styled(
                    format!("{}▏", ui.confirm.typed_confirm),
                    Style::default()
                        .fg(Color::Reset)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        }

        // 5. Command preview
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![
            Span::styled("Command: ", Style::default().fg(SUBTLE)),
            Span::styled(plan.command_preview.clone(), Style::default().fg(ACCENT)),
        ]));
    }

    let content_area = Rect {
        height: inner.height.saturating_sub(2),
        ..inner
    };
    let action_area = Rect {
        y: inner.bottom().saturating_sub(1),
        height: 1,
        ..inner
    };

    f.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }),
        content_area,
    );

    let can_run = ui.can_execute_confirm();
    let confirm_style = if can_run {
        Style::default()
            .bg(DANGER_BG)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().bg(MUTED).fg(Color::Black)
    };
    let confirm_label = if ui.confirm.loading_plan {
        " Validating... "
    } else if has_critical {
        " [Enter] Confirm (requires YES) "
    } else if can_run {
        " [Enter / y] Execute Removal "
    } else {
        " [Blocked] Cannot Remove "
    };

    let actions = Line::from(vec![
        Span::styled(confirm_label, confirm_style),
        Span::raw("   "),
        Span::styled(
            " [Esc] Cancel ",
            Style::default().bg(HIGHLIGHT_BG).fg(Color::White),
        ),
    ]);
    f.render_widget(
        Paragraph::new(actions).alignment(Alignment::Right),
        action_area,
    );
}

fn shorten_home(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME") {
        if let Some(rest) = path.strip_prefix(&home) {
            return format!("~{rest}");
        }
    }
    path.to_string()
}
