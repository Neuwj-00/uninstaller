use crate::tui::state::{ScreenMode, UiState};
use crate::tui::theme::*;
use ratatui::{
    layout::{Alignment, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        block::{Position, Title},
        Block, BorderType, Borders, List, ListItem, Paragraph, Scrollbar, ScrollbarOrientation,
        ScrollbarState, Wrap,
    },
    Frame,
};
use uninstaller::engine::models::{format_bytes, RiskLevel};
use uninstaller::engine::search::MatchKind;

pub fn render(f: &mut Frame, ui: &mut UiState, area: Rect) {
    let is_focused = ui.screen == ScreenMode::Normal;
    let border_color = if is_focused { ACCENT } else { MUTED };

    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            format!(" Packages · {} ", ui.filter_preset.label()),
            Style::default()
                .fg(if is_focused { ACCENT } else { SUBTLE })
                .add_modifier(Modifier::BOLD),
        ));

    if !ui.matches.is_empty() {
        let pos = ui.list_state.selected().map(|i| i + 1).unwrap_or(0);
        let pos_title = Title::from(Span::styled(
            format!(" {pos}/{} ", ui.matches.len()),
            Style::default().fg(MUTED),
        ))
        .alignment(Alignment::Right)
        .position(Position::Top);
        block = block.title(pos_title);
    }

    let inner = block.inner(area);
    ui.list_area = inner;
    f.render_widget(block, area);

    if let Some(err) = &ui.list_error {
        let msg = Paragraph::new(err.as_str())
            .style(Style::default().fg(DANGER))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true });
        f.render_widget(msg, centered_vertical(inner, 3));
        return;
    }

    if ui.loading_packages && ui.active_packages().is_empty() {
        let sp = SPINNER_FRAMES[ui.tick % SPINNER_FRAMES.len()];
        let msg = Paragraph::new(format!("{sp} Loading package catalog & metadata..."))
            .style(Style::default().fg(ACCENT))
            .alignment(Alignment::Center);
        f.render_widget(msg, centered_vertical(inner, 1));
        return;
    }

    if ui.matches.is_empty() {
        let text = if !ui.search_query.trim().is_empty() {
            format!("No packages match \"{}\"", ui.search_query.trim())
        } else {
            format!("No packages in '{}' view.", ui.filter_preset.label())
        };
        let msg = Paragraph::new(text)
            .style(Style::default().fg(MUTED))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true });
        f.render_widget(msg, centered_vertical(inner, 2));
        return;
    }

    let Some(cache) = ui.active_cache() else {
        return;
    };

    let row_width = inner.width.saturating_sub(3) as usize;
    let show_bar = row_width >= 48 && cache.max_pkg_bytes > 0;
    let max_bytes = cache.max_pkg_bytes;

    let items: Vec<ListItem> = ui
        .matches
        .iter()
        .map(|m| {
            let pkg = &cache.packages[m.pkg_idx];
            let is_queued = ui.queued_ids.contains(&pkg.id);

            let glyph = if is_queued {
                Span::styled("● ", Style::default().fg(DANGER))
            } else {
                Span::styled("○ ", Style::default().fg(MUTED))
            };

            // Compact inline badges
            let mut badges: Vec<(&str, Color)> = Vec::new();
            match pkg.risk.level {
                RiskLevel::Critical => badges.push(("!", DANGER)),
                RiskLevel::Caution => badges.push(("△", WARNING)),
                RiskLevel::Normal => {}
            }
            if pkg.is_orphan {
                badges.push(("ORPH", WARNING));
            } else if pkg.is_foreign {
                badges.push(("AUR", ACCENT_ALT));
            }

            let match_badge = match m.kind {
                MatchKind::Fuzzy => Some(("~", WARNING)),
                MatchKind::Description => Some(("≡", ACCENT_ALT)),
                _ => None,
            };

            let size_str = format!("{:>9}", format_bytes(pkg.size_bytes));
            let bar_width = if show_bar { 6 } else { 0 }; // " " + 5 chars
            let badge_width: usize = badges.iter().map(|(t, _)| t.chars().count() + 1).sum();
            let match_badge_w = match_badge.map(|_| 2).unwrap_or(0);

            let right_total = size_str.chars().count() + bar_width + match_badge_w;
            let name_budget = row_width.saturating_sub(2 + badge_width + right_total + 1);
            let name_str = truncate_end(&pkg.name, name_budget);
            let name_len = name_str.chars().count();

            let gap = row_width
                .saturating_sub(2 + name_len + badge_width + right_total)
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
                Style::default().fg(WARNING).add_modifier(Modifier::BOLD)
            };

            let mut spans = Vec::new();
            spans.push(glyph);
            spans.extend(build_highlighted_name_spans(
                &name_str,
                &m.matched_chars,
                base_name_style,
                hl_name_style,
            ));

            for (text, color) in badges {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    text,
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ));
            }

            spans.push(Span::raw(" ".repeat(gap)));

            if let Some((sym, color)) = match_badge {
                spans.push(Span::styled(sym, Style::default().fg(color)));
                spans.push(Span::raw(" "));
            }

            let size_color = if pkg.size_bytes >= 200 * 1024 * 1024 {
                WARNING
            } else if pkg.size_bytes >= 50 * 1024 * 1024 {
                ACCENT
            } else {
                SUBTLE
            };
            spans.push(Span::styled(size_str, Style::default().fg(size_color)));

            if show_bar {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    mini_bar(pkg.size_bytes, max_bytes, 5),
                    Style::default().fg(if pkg.size_bytes >= 150 * 1024 * 1024 {
                        WARNING
                    } else {
                        MUTED
                    }),
                ));
            }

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

    f.render_stateful_widget(list, list_render_area, &mut ui.list_state);

    if ui.matches.len() > inner.height as usize {
        let selected_pos = ui.list_state.selected().unwrap_or(0);
        let mut sb_state = ScrollbarState::new(ui.matches.len()).position(selected_pos);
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
            &mut sb_state,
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
