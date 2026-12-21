use crate::app::{App, InputMode, SimStatus, StatusKind};
use crate::managers::SimulationResult;
use crate::safety::RiskLevel;
use crate::search::MatchKind;
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        block::{Position, Title},
        Block, BorderType, Borders, Clear, List, ListItem, Padding, Paragraph, Scrollbar,
        ScrollbarOrientation, ScrollbarState, Wrap,
    },
    Frame,
};

const ACCENT: Color = Color::Cyan;
const MUTED: Color = Color::DarkGray;
const SUBTLE: Color = Color::Gray;
const DANGER: Color = Color::LightRed;
const SUCCESS: Color = Color::Green;
const WARNING: Color = Color::Yellow;
const HIGHLIGHT_BG: Color = Color::Indexed(236);

const SPINNER_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn ui(f: &mut Frame, app: &mut App) {
    let size = f.size();
    if size.width < 20 || size.height < 10 {
        let msg = Paragraph::new("Terminal too small")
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
            Constraint::Min(6),
            Constraint::Length(1),
        ])
        .split(size);

    render_header(f, app, outer[0]);
    render_body(f, app, outer[1]);
    render_footer(f, app, outer[2]);

    match app.input_mode {
        InputMode::Confirm => render_confirm_modal(f, app, size),
        InputMode::Executing | InputMode::Done => render_execution_modal(f, app, size),
        InputMode::Help => render_help_modal(f, size),
        InputMode::Normal | InputMode::Search => {}
    }
}

fn render_header(f: &mut Frame, app: &mut App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(MUTED))
        .padding(Padding::horizontal(1));

    let inner = block.inner(area);
    f.render_widget(block, area);

    app.tab_areas.clear();

    let mut spans: Vec<Span> = Vec::new();
    let title_str = "◆ UNINSTALLER";
    spans.push(Span::styled(
        title_str,
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::styled("  │  ", Style::default().fg(MUTED)));

    let mut cursor_x = inner.x + title_str.chars().count() as u16 + 5;

    for (idx, mgr) in app.managers.iter().enumerate() {
        let label = format!(" [{}] {} ", idx + 1, mgr.name());
        let label_len = label.chars().count() as u16;
        let is_active = idx == app.active_manager_idx;

        let tab_rect = Rect {
            x: cursor_x,
            y: inner.y,
            width: label_len.min(inner.right().saturating_sub(cursor_x)),
            height: 1,
        };
        if tab_rect.width > 0 {
            app.tab_areas.push((idx, tab_rect));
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

    let right_badge = if !app.selected_for_removal.is_empty() {
        let n = app.selected_for_removal.len();
        Span::styled(
            format!(" ● {n} queued "),
            Style::default()
                .bg(Color::Red)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
    } else if app.loading_packages {
        let sp = SPINNER_FRAMES[app.tick % SPINNER_FRAMES.len()];
        Span::styled(format!("{sp} Loading..."), Style::default().fg(ACCENT))
    } else {
        let count = app.active_packages().len();
        if count > 0 {
            Span::styled(format!("{count} installed"), Style::default().fg(MUTED))
        } else {
            Span::raw("")
        }
    };

    let right_width = right_badge.width() as u16;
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
            Paragraph::new(Line::from(right_badge)).alignment(Alignment::Right),
            right_area,
        );
    } else {
        f.render_widget(Paragraph::new(Line::from(spans)), inner);
    }
}

fn render_body(f: &mut Frame, app: &mut App, area: Rect) {
    if area.width >= 90 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(area);

        let left_area = Rect {
            width: cols[0].width.saturating_sub(1),
            ..cols[0]
        };
        render_package_pane(f, app, left_area);
        render_inspector_pane(f, app, cols[1]);
    } else {
        render_package_pane(f, app, area);
    }
}

fn render_package_pane(f: &mut Frame, app: &mut App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(5)])
        .split(area);

    render_search_bar(f, app, chunks[0]);
    render_package_list(f, app, chunks[1]);
}

fn render_search_bar(f: &mut Frame, app: &App, area: Rect) {
    let is_searching = app.input_mode == InputMode::Search;
    let border_color = if is_searching { ACCENT } else { MUTED };

    let title = if is_searching {
        Span::styled(
            " Search: ",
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

    let total = app.active_packages().len();
    let count_line = if app.search_query.trim().is_empty() {
        Line::from(Span::styled(
            format!("{total} pkgs"),
            Style::default().fg(SUBTLE),
        ))
    } else if app.fuzzy_match_count > 0 {
        Line::from(vec![
            Span::styled(
                format!("~{} fuzzy · ", app.fuzzy_match_count),
                Style::default().fg(WARNING),
            ),
            Span::styled(
                format!("{} / {total}", app.search_matches.len()),
                Style::default().fg(SUBTLE),
            ),
        ])
    } else {
        Line::from(Span::styled(
            format!("{} / {total}", app.search_matches.len()),
            Style::default().fg(SUBTLE),
        ))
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

    if app.search_query.is_empty() && !is_searching {
        input_spans.push(Span::styled(
            "Filter (typo-tolerant fuzzy search)...",
            Style::default().fg(MUTED),
        ));
    } else {
        let max_query_chars = input_width.saturating_sub(4) as usize;
        let display_query = tail_chars(&app.search_query, max_query_chars);
        input_spans.push(Span::styled(
            display_query,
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

fn render_package_list(f: &mut Frame, app: &mut App, area: Rect) {
    let is_focused = app.input_mode == InputMode::Normal;
    let border_color = if is_focused { ACCENT } else { MUTED };

    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            " Packages ",
            Style::default()
                .fg(if is_focused { ACCENT } else { SUBTLE })
                .add_modifier(Modifier::BOLD),
        ));

    if !app.search_matches.is_empty() {
        let pos = app.state.selected().map(|i| i + 1).unwrap_or(0);
        let pos_title = Title::from(Span::styled(
            format!(" {pos}/{} ", app.search_matches.len()),
            Style::default().fg(MUTED),
        ))
        .alignment(Alignment::Right)
        .position(Position::Top);
        block = block.title(pos_title);
    }

    let inner = block.inner(area);
    app.list_area = inner;
    f.render_widget(block, area);

    if let Some(err) = &app.list_error {
        let msg = Paragraph::new(err.as_str())
            .style(Style::default().fg(DANGER))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true });
        f.render_widget(msg, centered_vertical(inner, 3));
        return;
    }

    if app.loading_packages && app.active_packages().is_empty() {
        let sp = SPINNER_FRAMES[app.tick % SPINNER_FRAMES.len()];
        let msg = Paragraph::new(format!("{sp} Loading installed packages..."))
            .style(Style::default().fg(ACCENT))
            .alignment(Alignment::Center);
        f.render_widget(msg, centered_vertical(inner, 1));
        return;
    }

    if app.search_matches.is_empty() {
        let text = if app.search_query.trim().is_empty() {
            "No installed packages found.".to_string()
        } else {
            format!("No packages match \"{}\"", app.search_query.trim())
        };
        let msg = Paragraph::new(text)
            .style(Style::default().fg(MUTED))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true });
        f.render_widget(msg, centered_vertical(inner, 2));
        return;
    }

    let Some(cache) = app.active_cache() else {
        return;
    };

    // Reserve space for highlight_symbol ("▌ ", width 2) and right scrollbar (width 1)
    let row_width = inner.width.saturating_sub(3) as usize;
    let items: Vec<ListItem> = app
        .search_matches
        .iter()
        .map(|m| {
            let pkg = &cache.packages[m.pkg_idx];
            let risk = cache
                .risks
                .get(m.pkg_idx)
                .map(|r| r.level)
                .unwrap_or(RiskLevel::Normal);
            let is_queued = app.selected_for_removal.contains(&pkg.id);

            let glyph = if is_queued {
                Span::styled("● ", Style::default().fg(DANGER))
            } else {
                Span::styled("○ ", Style::default().fg(MUTED))
            };

            let tag_str = match risk {
                RiskLevel::Critical => " !",
                RiskLevel::Caution => " △",
                RiskLevel::Normal => "",
            };
            let fuzzy_tag = if m.kind == MatchKind::Fuzzy { "~" } else { "" };

            let ver_max = (row_width / 3).clamp(8, 22);
            let ver_str = truncate_end(&pkg.version, ver_max);
            let ver_len = ver_str.chars().count();
            let extra_len = tag_str.chars().count() + fuzzy_tag.chars().count();

            let name_budget = row_width.saturating_sub(2 + ver_len + extra_len + 2);
            let name_str = truncate_end(&pkg.name, name_budget);
            let name_len = name_str.chars().count();

            let gap = row_width
                .saturating_sub(2 + name_len + ver_len + extra_len)
                .max(1);

            let base_name_style = if is_queued {
                Style::default().fg(DANGER).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Reset)
            };
            let hl_name_style = if is_queued {
                Style::default()
                    .fg(WARNING)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                Style::default()
                    .fg(WARNING)
                    .add_modifier(Modifier::BOLD)
            };

            let mut spans = Vec::new();
            spans.push(glyph);
            spans.extend(build_highlighted_name_spans(
                &name_str,
                &m.matched_chars,
                base_name_style,
                hl_name_style,
            ));

            if !tag_str.is_empty() {
                let tag_color = match risk {
                    RiskLevel::Critical => DANGER,
                    RiskLevel::Caution => WARNING,
                    RiskLevel::Normal => MUTED,
                };
                spans.push(Span::styled(
                    tag_str,
                    Style::default().fg(tag_color).add_modifier(Modifier::BOLD),
                ));
            }

            spans.push(Span::raw(" ".repeat(gap)));

            if !fuzzy_tag.is_empty() {
                spans.push(Span::styled("~", Style::default().fg(WARNING)));
            }
            spans.push(Span::styled(ver_str, Style::default().fg(SUBTLE)));

            ListItem::new(Line::from(spans))
        })
        .collect();

    let list_render_area = Rect {
        width: inner.width.saturating_sub(1),
        ..inner
    };

    let list = List::new(items)
        .highlight_style(
            Style::default()
                .bg(HIGHLIGHT_BG)
                .fg(ACCENT)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▌ ");

    f.render_stateful_widget(list, list_render_area, &mut app.state);

    if app.search_matches.len() > inner.height as usize {
        let selected_pos = app.state.selected().unwrap_or(0);
        let mut scrollbar_state =
            ScrollbarState::new(app.search_matches.len()).position(selected_pos);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .track_style(Style::default().fg(MUTED))
            .thumb_symbol("█")
            .thumb_style(Style::default().fg(SUBTLE));

        f.render_stateful_widget(
            scrollbar,
            area.inner(&Margin {
                vertical: 1,
                horizontal: 0,
            }),
            &mut scrollbar_state,
        );
    }
}

fn build_highlighted_name_spans(
    name: &str,
    matched_chars: &[usize],
    base_style: Style,
    hl_style: Style,
) -> Vec<Span<'static>> {
    if matched_chars.is_empty() {
        return vec![Span::styled(name.to_string(), base_style)];
    }

    let mut spans = Vec::new();
    let mut cur = String::new();
    let mut cur_hl = false;

    for (idx, ch) in name.chars().enumerate() {
        let is_hl = matched_chars.contains(&idx);
        if idx == 0 {
            cur_hl = is_hl;
            cur.push(ch);
        } else if is_hl == cur_hl {
            cur.push(ch);
        } else {
            spans.push(Span::styled(
                std::mem::take(&mut cur),
                if cur_hl { hl_style } else { base_style },
            ));
            cur_hl = is_hl;
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        spans.push(Span::styled(cur, if cur_hl { hl_style } else { base_style }));
    }
    spans
}

fn render_inspector_pane(f: &mut Frame, app: &App, area: Rect) {
    let queue_height = if area.height >= 24 {
        9
    } else if area.height >= 16 {
        7
    } else {
        5
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(7), Constraint::Length(queue_height)])
        .split(area);

    render_details_card(f, app, chunks[0]);
    render_queue_card(f, app, chunks[1]);
}

fn render_details_card(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(MUTED))
        .title(Span::styled(
            " Details ",
            Style::default().fg(SUBTLE).add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::new(1, 1, 0, 0));

    let inner = block.inner(area);
    f.render_widget(block, area);

    let (Some(pkg), Some(cache)) = (app.highlighted_package(), app.active_cache()) else {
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

    if let Some(risk) = app.highlighted_risk() {
        match risk.level {
            RiskLevel::Critical => {
                lines.push(Line::from(Span::styled(
                    format!(
                        "⚠ CRITICAL: {}",
                        risk.reason.unwrap_or("Core system package")
                    ),
                    Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
                )));
            }
            RiskLevel::Caution => {
                lines.push(Line::from(Span::styled(
                    format!(
                        "△ CAUTION: {}",
                        risk.reason.unwrap_or("Important system component")
                    ),
                    Style::default().fg(WARNING),
                )));
            }
            RiskLevel::Normal => {}
        }
    }

    lines.push(Line::from(Span::styled(
        "─".repeat(inner.width as usize),
        Style::default().fg(MUTED),
    )));

    match cache.details_cache.get(&pkg.id) {
        Some(Ok(details)) => {
            if let Some(desc) = &details.description {
                lines.push(Line::from(Span::styled(
                    desc.clone(),
                    Style::default().fg(Color::Reset),
                )));
                lines.push(Line::raw(""));
            }

            for (key, val) in &details.fields {
                let label = format!("{key:<14} ");
                lines.push(Line::from(vec![
                    Span::styled(label, Style::default().fg(SUBTLE)),
                    Span::styled(val.clone(), Style::default().fg(Color::Reset)),
                ]));
            }
        }
        Some(Err(err)) => {
            lines.push(Line::from(Span::styled(
                format!("Could not load details: {err}"),
                Style::default().fg(DANGER),
            )));
        }
        None => {
            lines.push(Line::from(Span::styled(
                "Loading package details...",
                Style::default().fg(MUTED),
            )));
        }
    }

    let para = Paragraph::new(lines).wrap(Wrap { trim: true });
    f.render_widget(para, inner);
}

fn render_queue_card(f: &mut Frame, app: &App, area: Rect) {
    let count = app.selected_for_removal.len();
    let border_color = if count > 0 { DANGER } else { MUTED };
    let title_color = if count > 0 { DANGER } else { SUBTLE };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            format!(" Removal Queue ({count}) "),
            Style::default()
                .fg(title_color)
                .add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::horizontal(1));

    let inner = block.inner(area);
    f.render_widget(block, area);

    if count == 0 {
        let hint = Paragraph::new("Mark packages with [Space] to queue them for removal.")
            .style(Style::default().fg(MUTED))
            .wrap(Wrap { trim: true });
        f.render_widget(hint, inner);
        return;
    }

    let summaries = app.queued_package_summaries();
    let max_rows = inner.height.saturating_sub(1) as usize;
    let mut lines: Vec<Line> = Vec::new();

    let show = if summaries.len() <= max_rows {
        summaries.len()
    } else {
        max_rows.saturating_sub(1)
    };

    for (name, ver, risk) in summaries.iter().take(show) {
        let mut row = vec![
            Span::styled("● ", Style::default().fg(DANGER)),
            Span::styled(name.clone(), Style::default().fg(Color::Reset)),
            Span::styled(format!(" ({ver})"), Style::default().fg(MUTED)),
        ];
        if *risk == RiskLevel::Critical {
            row.push(Span::styled(
                " !",
                Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
            ));
        }
        lines.push(Line::from(row));
    }
    if summaries.len() > show {
        let rem = summaries.len() - show;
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
                Span::styled(" Validate & Uninstall  ", Style::default().fg(SUBTLE)),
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

fn render_footer(f: &mut Frame, app: &App, area: Rect) {
    let hints: Vec<(&str, &str)> = match app.input_mode {
        InputMode::Normal => vec![
            ("↑↓/jk", "Move"),
            ("Space", "Mark"),
            ("/", "Search"),
            ("Tab", "Manager"),
            ("Enter", "Uninstall"),
            ("?", "Help"),
            ("q", "Quit"),
        ],
        InputMode::Search => vec![
            ("Type", "Fuzzy filter"),
            ("↑↓", "Navigate"),
            ("Enter", "Keep"),
            ("Esc", "Clear"),
        ],
        InputMode::Confirm => {
            if app.confirm.has_critical {
                vec![("Type YES + Enter", "Force remove"), ("Esc", "Cancel")]
            } else {
                vec![("Enter/y", "Confirm"), ("Esc/n", "Cancel")]
            }
        }
        InputMode::Executing => vec![("↑↓/PgUp/PgDn", "Scroll logs")],
        InputMode::Done => vec![("↑↓/PgUp/PgDn", "Scroll"), ("Enter/Esc", "Return")],
        InputMode::Help => vec![("Esc/?/q", "Close")],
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

    let status_span = if let Some(status) = &app.status {
        let color = match status.kind {
            StatusKind::Info => ACCENT,
            StatusKind::Success => SUCCESS,
            StatusKind::Warning => WARNING,
            StatusKind::Error => DANGER,
        };
        Some(Span::styled(
            status.text.clone(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ))
    } else {
        None
    };

    if let Some(st) = status_span {
        let st_width = (st.width() as u16).min(area.width / 2);
        let left_width = area.width.saturating_sub(st_width + 2);
        let left_area = Rect {
            width: left_width,
            ..area
        };
        let right_area = Rect {
            x: area.right().saturating_sub(st_width),
            width: st_width,
            ..area
        };
        f.render_widget(Paragraph::new(Line::from(left_spans)), left_area);
        f.render_widget(
            Paragraph::new(Line::from(st)).alignment(Alignment::Right),
            right_area,
        );
    } else {
        f.render_widget(Paragraph::new(Line::from(left_spans)), area);
    }
}

fn render_confirm_modal(f: &mut Frame, app: &App, screen: Rect) {
    let summaries = app.queued_package_summaries();
    let max_items_shown = 6usize;
    let list_rows = summaries.len().min(max_items_shown)
        + usize::from(summaries.len() > max_items_shown);
    let extra_height = u16::from(app.confirm.has_critical) * 3
        + u16::from(app.confirm.pre_check_error.is_some()) * 2
        + 4;

    let width = screen.width.saturating_sub(4).clamp(44, 78);
    let height = (list_rows as u16 + 11 + extra_height).min(screen.height.saturating_sub(2));
    let modal = centered_rect_fixed(width, height, screen);

    f.render_widget(Clear, modal);

    let border_color = if app.confirm.pre_check_error.is_some()
        || app.confirm.has_critical
        || matches!(
            app.confirm.simulation,
            SimStatus::Done(SimulationResult::Blocked { .. })
        ) {
        DANGER
    } else {
        WARNING
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            " Confirm Uninstall & Safety Check ",
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::new(2, 2, 1, 1));

    let inner = block.inner(modal);
    f.render_widget(block, modal);

    let mgr_name = app
        .active_manager()
        .map(|m| m.name())
        .unwrap_or("Package Manager");

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::raw("Remove "),
        Span::styled(
            format!("{} package(s)", summaries.len()),
            Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(" using {mgr_name}?")),
    ]));
    lines.push(Line::raw(""));

    for (name, ver, risk) in summaries.iter().take(max_items_shown) {
        let mut row = vec![
            Span::styled("  ● ", Style::default().fg(DANGER)),
            Span::styled(name.clone(), Style::default().fg(Color::Reset)),
            Span::styled(format!(" ({ver})"), Style::default().fg(MUTED)),
        ];
        if *risk == RiskLevel::Critical {
            row.push(Span::styled(
                "  [CRITICAL]",
                Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
            ));
        } else if *risk == RiskLevel::Caution {
            row.push(Span::styled("  [caution]", Style::default().fg(WARNING)));
        }
        lines.push(Line::from(row));
    }
    if summaries.len() > max_items_shown {
        let extra = summaries.len() - max_items_shown;
        lines.push(Line::from(Span::styled(
            format!("  … and {extra} more"),
            Style::default().fg(SUBTLE),
        )));
    }

    lines.push(Line::raw(""));

    // Pre-check error (lock / invalid package ID) or Dry-run validation result
    if let Some(err) = &app.confirm.pre_check_error {
        lines.push(Line::from(vec![
            Span::styled(
                "✕ Blocked: ",
                Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
            ),
            Span::styled(err.clone(), Style::default().fg(DANGER)),
        ]));
    } else {
        match &app.confirm.simulation {
            SimStatus::Idle => {}
            SimStatus::Running => {
                let sp = SPINNER_FRAMES[app.tick % SPINNER_FRAMES.len()];
                lines.push(Line::from(Span::styled(
                    format!("{sp} Running dependency dry-run check..."),
                    Style::default().fg(ACCENT),
                )));
            }
            SimStatus::Done(SimulationResult::Verified {
                total_packages,
                extra_deps,
            }) => {
                lines.push(Line::from(vec![
                    Span::styled(
                        "✓ Verified: ",
                        Style::default().fg(SUCCESS).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(format!(
                        "{} total package(s) will be removed.",
                        total_packages.len()
                    )),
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
                        Span::styled("  Also removes: ", Style::default().fg(WARNING)),
                        Span::styled(preview, Style::default().fg(SUBTLE)),
                    ]));
                }
            }
            SimStatus::Done(SimulationResult::Blocked { reason }) => {
                let short_reason = truncate_end(&reason.replace('\n', " "), 180);
                lines.push(Line::from(vec![
                    Span::styled(
                        "✕ Conflict: ",
                        Style::default().fg(DANGER).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(short_reason, Style::default().fg(DANGER)),
                ]));
            }
            SimStatus::Done(SimulationResult::NotSupported) => {
                lines.push(Line::from(Span::styled(
                    "i Dry-run simulation is not available for this manager.",
                    Style::default().fg(SUBTLE),
                )));
            }
        }
    }

    if app.confirm.has_critical {
        let crit_names: Vec<String> = app
            .confirm
            .critical_packages
            .iter()
            .map(|(n, r)| format!("{n} ({r})"))
            .collect();
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![
            Span::styled(
                "⚠ Critical system package(s): ",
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
                format!("{}▏", app.confirm.typed_confirm),
                Style::default()
                    .fg(Color::Reset)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
    }

    let cmd_preview = app
        .active_manager()
        .map(|m| m.describe_remove_command(&app.selected_for_removal))
        .unwrap_or_default();

    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        Span::styled("Command: ", Style::default().fg(SUBTLE)),
        Span::styled(cmd_preview, Style::default().fg(ACCENT)),
    ]));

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

    let can_confirm = app.can_confirm_removal();
    let confirm_style = if can_confirm {
        Style::default()
            .bg(Color::Red)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().bg(MUTED).fg(Color::Black)
    };
    let confirm_label = if app.confirm.has_critical {
        " [Enter] Confirm (requires YES) "
    } else if can_confirm {
        " [Enter / y] Confirm Uninstall "
    } else {
        " [Blocked] Cannot Uninstall "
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

fn render_execution_modal(f: &mut Frame, app: &mut App, screen: Rect) {
    let width = ((screen.width as u32 * 86) / 100) as u16;
    let height = ((screen.height as u32 * 84) / 100) as u16;
    let modal = centered_rect_fixed(
        width.max(46).min(screen.width.saturating_sub(2)),
        height.max(14).min(screen.height.saturating_sub(2)),
        screen,
    );

    f.render_widget(Clear, modal);

    let elapsed = app
        .execution_finished_elapsed
        .or_else(|| app.execution_started_at.map(|t| t.elapsed()))
        .unwrap_or_default()
        .as_secs();

    let (border_color, title_text) = match app.input_mode {
        InputMode::Executing => {
            let spinner = SPINNER_FRAMES[app.tick % SPINNER_FRAMES.len()];
            (
                ACCENT,
                format!(
                    " {spinner} Uninstalling {} package(s)... ({elapsed}s) ",
                    app.selected_for_removal.len()
                ),
            )
        }
        InputMode::Done => {
            if app.execution_success == Some(true) {
                (SUCCESS, format!(" ✓ Uninstall completed ({elapsed}s) "))
            } else {
                (DANGER, format!(" ✕ Uninstall failed ({elapsed}s) "))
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
            Constraint::Length(2),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(inner);

    let cmd_line = Paragraph::new(Line::from(vec![
        Span::styled(
            "$ ",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(app.execution_command.clone(), Style::default().fg(SUBTLE)),
    ]))
    .wrap(Wrap { trim: false });
    f.render_widget(cmd_line, chunks[0]);

    let log_area = Rect {
        width: chunks[1].width.saturating_sub(1),
        ..chunks[1]
    };

    let wrap_width = log_area.width.max(1) as usize;
    let total_wrapped_lines: usize = app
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
    let max_scroll = total_wrapped_lines.saturating_sub(view_height) as u16;
    if app.log_auto_scroll {
        app.log_scroll = max_scroll;
    } else {
        app.log_scroll = app.log_scroll.min(max_scroll);
    }

    let log_lines: Vec<Line> = app
        .logs
        .iter()
        .map(|l| {
            let style = if l.starts_with("ERROR") || l.contains("failed") {
                Style::default().fg(DANGER)
            } else if l.starts_with("[Process") {
                Style::default()
                    .fg(if app.execution_success == Some(true) {
                        SUCCESS
                    } else {
                        DANGER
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
        .scroll((app.log_scroll, 0));
    f.render_widget(log_para, log_area);

    if total_wrapped_lines > view_height {
        let mut sb_state =
            ScrollbarState::new(total_wrapped_lines).position(app.log_scroll as usize);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .track_style(Style::default().fg(MUTED))
            .thumb_symbol("█")
            .thumb_style(Style::default().fg(SUBTLE));
        f.render_stateful_widget(scrollbar, chunks[1], &mut sb_state);
    }

    let footer_line = if app.input_mode == InputMode::Done {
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
            Span::styled(" Scroll logs", Style::default().fg(SUBTLE)),
        ])
    } else if app.interrupt_armed_at.is_some() {
        Line::from(Span::styled(
            "⚠ Press Ctrl+C again within 3s to force interrupt (may leave DB locked!)",
            Style::default().fg(WARNING).add_modifier(Modifier::BOLD),
        ))
    } else {
        Line::from(vec![
            Span::styled("Running command...  ·  ", Style::default().fg(SUBTLE)),
            Span::styled(
                "↑↓ / PgUp / PgDn",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" Scroll logs", Style::default().fg(SUBTLE)),
        ])
    };
    f.render_widget(Paragraph::new(footer_line), chunks[2]);
}

fn render_help_modal(f: &mut Frame, screen: Rect) {
    let width = screen.width.saturating_sub(4).clamp(44, 68);
    let height = 20u16.min(screen.height.saturating_sub(4));
    let modal = centered_rect_fixed(width, height, screen);

    f.render_widget(Clear, modal);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .title(Span::styled(
            " Keyboard & Mouse Shortcuts ",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::new(2, 2, 1, 1));

    let inner = block.inner(modal);
    f.render_widget(block, modal);

    let rows = [
        ("↑ / ↓  or  k / j", "Move cursor up / down"),
        ("PgUp / PgDn", "Scroll by 10 packages"),
        ("g / G  or  Home / End", "Jump to top / bottom"),
        ("Space", "Toggle package in removal queue"),
        ("a", "Select / unselect all visible"),
        ("c", "Clear removal queue"),
        ("/  or  s", "Smart fuzzy search (typo-tolerant)"),
        ("Esc", "Clear filter or queue"),
        ("Tab  or  1..9", "Switch manager (instant cached)"),
        ("r", "Force refresh active manager"),
        ("Enter", "Validate (dry-run) & confirm removal"),
        ("Mouse Wheel / Click", "Scroll list / select row or tab"),
        ("q  or  Ctrl+C", "Quit (guarded during removal)"),
    ];

    let lines: Vec<Line> = rows
        .iter()
        .map(|(k, desc)| {
            Line::from(vec![
                Span::styled(
                    format!("{k:<22}"),
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(*desc, Style::default().fg(Color::Reset)),
            ])
        })
        .collect();

    f.render_widget(Paragraph::new(lines), inner);
}

fn centered_rect_fixed(width: u16, height: u16, r: Rect) -> Rect {
    let w = width.min(r.width);
    let h = height.min(r.height);
    let x = r.x + (r.width.saturating_sub(w)) / 2;
    let y = r.y + (r.height.saturating_sub(h)) / 2;
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn centered_vertical(r: Rect, height: u16) -> Rect {
    let h = height.min(r.height);
    let y = r.y + (r.height.saturating_sub(h)) / 2;
    Rect {
        x: r.x,
        y,
        width: r.width,
        height: h,
    }
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

fn tail_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    s.chars().skip(count - max_chars).collect()
}
