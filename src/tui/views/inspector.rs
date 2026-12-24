use crate::tui::state::{InspectorTab, UiState};
use crate::tui::theme::*;
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap},
    Frame,
};
use uninstaller::engine::models::{format_bytes, InstallReason, RiskLevel};

pub fn render(f: &mut Frame, ui: &UiState, area: Rect) {
    let queue_height = if area.height >= 26 {
        10
    } else if area.height >= 18 {
        8
    } else {
        6
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(queue_height)])
        .split(area);

    render_details_card(f, ui, chunks[0]);
    render_queue_card(f, ui, chunks[1]);
}

fn render_details_card(f: &mut Frame, ui: &UiState, area: Rect) {
    let tab_title = match ui.inspector_tab {
        InspectorTab::Overview => Line::from(vec![
            Span::styled(" Overview ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::styled("│", Style::default().fg(MUTED)),
            Span::styled(" Deps [i] ", Style::default().fg(MUTED)),
        ]),
        InspectorTab::Dependencies => Line::from(vec![
            Span::styled(" Overview ", Style::default().fg(MUTED)),
            Span::styled("│", Style::default().fg(MUTED)),
            Span::styled(" Deps [i] ", Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)),
        ]),
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(MUTED))
        .title(tab_title)
        .padding(Padding::new(1, 1, 0, 0));

    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(pkg) = ui.highlighted_package() else {
        let empty = Paragraph::new("No package selected")
            .style(Style::default().fg(MUTED))
            .alignment(Alignment::Center);
        f.render_widget(empty, centered_vertical(inner, 1));
        return;
    };

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(
            pkg.name.clone(),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("  {}", pkg.version), Style::default().fg(SUBTLE)),
    ]));

    if pkg.id != pkg.name {
        lines.push(Line::from(Span::styled(
            pkg.id.clone(),
            Style::default().fg(MUTED),
        )));
    }

    match pkg.risk.level {
        RiskLevel::Critical => {
            lines.push(Line::from(Span::styled(
                format!(
                    "⚠ CRITICAL: {}",
                    pkg.risk.reason.unwrap_or("Core system package")
                ),
                Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
            )));
        }
        RiskLevel::Caution => {
            lines.push(Line::from(Span::styled(
                format!(
                    "△ CAUTION: {}",
                    pkg.risk.reason.unwrap_or("Important system component")
                ),
                Style::default().fg(WARNING),
            )));
        }
        RiskLevel::Normal => {}
    }

    lines.push(Line::from(Span::styled(
        "─".repeat(inner.width as usize),
        Style::default().fg(MUTED),
    )));

    match ui.inspector_tab {
        InspectorTab::Overview => {
            if let Some(desc) = &pkg.description {
                lines.push(Line::from(Span::styled(
                    desc.clone(),
                    Style::default().fg(Color::Reset),
                )));
                lines.push(Line::raw(""));
            }

            let reason_str = match (pkg.install_reason, pkg.is_orphan) {
                (_, true) => "Orphan (unused dependency)",
                (InstallReason::Explicit, _) => "Explicitly installed",
                (InstallReason::Dependency, _) => "Installed as dependency",
                (InstallReason::Unknown, _) => "Installed",
            };

            let mut kv: Vec<(&str, String, Color)> = vec![
                ("Size", format_bytes(pkg.size_bytes), ACCENT),
                (
                    "Reason",
                    reason_str.to_string(),
                    if pkg.is_orphan { WARNING } else { Color::Reset },
                ),
            ];
            if let Some(repo) = &pkg.repo {
                kv.push((
                    "Source",
                    repo.clone(),
                    if pkg.is_foreign { ACCENT_ALT } else { Color::Reset },
                ));
            }
            if let Some(arch) = &pkg.architecture {
                kv.push(("Arch", arch.clone(), Color::Reset));
            }
            if let Some(date) = &pkg.install_date {
                kv.push(("Installed", date.clone(), Color::Reset));
            }
            if let Some(lic) = &pkg.licenses {
                kv.push(("License", lic.clone(), Color::Reset));
            }
            if let Some(url) = &pkg.url {
                kv.push(("URL", url.clone(), SUBTLE));
            }

            for (label, val, color) in kv {
                lines.push(Line::from(vec![
                    Span::styled(format!("{label:<11} "), Style::default().fg(SUBTLE)),
                    Span::styled(val, Style::default().fg(color)),
                ]));
            }

            if !pkg.required_by.is_empty() {
                lines.push(Line::raw(""));
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("Required by ({}): ", pkg.required_by.len()),
                        Style::default().fg(WARNING).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        pkg.required_by.join(", "),
                        Style::default().fg(SUBTLE),
                    ),
                ]));
            }
        }
        InspectorTab::Dependencies => {
            // Reverse dependencies (impact warning)
            if pkg.required_by.is_empty() {
                lines.push(Line::from(Span::styled(
                    "✓ Required By: None (safe to remove independently)",
                    Style::default().fg(SUCCESS),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    format!("⚠ Required By ({}):", pkg.required_by.len()),
                    Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(Span::styled(
                    format!("  {}", pkg.required_by.join(", ")),
                    Style::default().fg(Color::Reset),
                )));
            }

            if !pkg.optional_for.is_empty() {
                lines.push(Line::raw(""));
                lines.push(Line::from(Span::styled(
                    format!("Optional For ({}):", pkg.optional_for.len()),
                    Style::default().fg(WARNING),
                )));
                lines.push(Line::from(Span::styled(
                    format!("  {}", pkg.optional_for.join(", ")),
                    Style::default().fg(SUBTLE),
                )));
            }

            lines.push(Line::raw(""));
            if pkg.depends_on.is_empty() {
                lines.push(Line::from(Span::styled(
                    "Depends On: None / unavailable",
                    Style::default().fg(MUTED),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    format!("Depends On ({}):", pkg.depends_on.len()),
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(Span::styled(
                    format!("  {}", pkg.depends_on.join(", ")),
                    Style::default().fg(SUBTLE),
                )));
            }
        }
    }

    let para = Paragraph::new(lines).wrap(Wrap { trim: true });
    f.render_widget(para, inner);
}

fn render_queue_card(f: &mut Frame, ui: &UiState, area: Rect) {
    let count = ui.queued_ids.len();
    let border_color = if count > 0 { DANGER } else { MUTED };
    let title_color = if count > 0 { DANGER } else { SUBTLE };

    let title = if count > 0 {
        let direct = ui.queued_direct_bytes();
        if direct > 0 {
            format!(" Removal Queue ({count} · ≥ {}) ", format_bytes(direct))
        } else {
            format!(" Removal Queue ({count}) ")
        }
    } else {
        " Removal Queue (0) ".to_string()
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            title,
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::horizontal(1));

    let inner = block.inner(area);
    f.render_widget(block, area);

    if count == 0 {
        let hint = Paragraph::new(
            "Press [Space] to mark packages.\nPress [o] to jump straight to Orphans.",
        )
        .style(Style::default().fg(MUTED))
        .wrap(Wrap { trim: true });
        f.render_widget(hint, inner);
        return;
    }

    let queued = ui.queued_packages();
    let max_rows = inner.height.saturating_sub(1) as usize;
    let show = if queued.len() <= max_rows {
        queued.len()
    } else {
        max_rows.saturating_sub(1)
    };

    let mut lines: Vec<Line> = Vec::new();
    for pkg in queued.iter().take(show) {
        let mut row = vec![
            Span::styled("● ", Style::default().fg(DANGER)),
            Span::styled(pkg.name.clone(), Style::default().fg(Color::Reset)),
            Span::styled(
                format!("  {}", format_bytes(pkg.size_bytes)),
                Style::default().fg(MUTED),
            ),
        ];
        if pkg.risk.level == RiskLevel::Critical {
            row.push(Span::styled(
                " !",
                Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
            ));
        }
        lines.push(Line::from(row));
    }

    if queued.len() > show {
        let rem = queued.len() - show;
        lines.push(Line::from(Span::styled(
            format!("  … and {rem} more"),
            Style::default().fg(SUBTLE),
        )));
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

    f.render_widget(Paragraph::new(lines), body_area);
    if inner.height >= 2 {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    "Enter",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(" Plan & Deep Clean  ", Style::default().fg(SUBTLE)),
                Span::styled(
                    "c",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(" Clear", Style::default().fg(SUBTLE)),
            ])),
            footer_area,
        );
    }
}
