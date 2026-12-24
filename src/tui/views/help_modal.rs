use crate::tui::theme::*;
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph},
    Frame,
};

pub fn render(f: &mut Frame, screen: Rect) {
    let width = screen.width.saturating_sub(4).clamp(48, 72);
    let height = 24u16.min(screen.height.saturating_sub(2));
    let modal = centered_rect_fixed(width, height, screen);

    f.render_widget(Clear, modal);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .title(Span::styled(
            " Keyboard & Mouse Reference ",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .padding(Padding::new(2, 2, 1, 1));

    let inner = block.inner(modal);
    f.render_widget(block, modal);

    let rows = [
        ("↑ / ↓  or  k / j", "Move cursor up / down"),
        ("PgUp / PgDn", "Scroll by 10 packages"),
        ("g / G  or  Home / End", "Jump to top / bottom"),
        ("Space", "Add / remove package from queue"),
        ("a", "Queue / unqueue all visible"),
        ("c", "Clear removal queue"),
        ("/  or  s", "Smart Search (fuzzy + descriptions)"),
        ("f  /  o", "Cycle filter chips / jump to Orphans"),
        ("S", "Cycle sort order (Size / Name / Risk)"),
        ("i", "Toggle Inspector tab (Overview / Deps)"),
        ("Tab  or  1..9", "Switch package backend (cached)"),
        ("r", "Force reload active package catalog"),
        ("Enter", "Open Removal Planner & Deep Clean"),
        ("← / →  (in Planner)", "Switch removal mode (Std/Clean/Purge)"),
        ("↑↓ + Space (Planner)", "Toggle leftover config/cache cleanup"),
        ("H", "View Removal History & reinstall cmds"),
        ("Mouse Wheel / Click", "Scroll / click tabs, filters, or rows"),
        ("q  or  Ctrl+C", "Quit (guarded during removal)"),
    ];

    let lines: Vec<Line> = rows
        .iter()
        .map(|(k, desc)| {
            Line::from(vec![
                Span::styled(
                    format!("{k:<23}"),
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(*desc, Style::default().fg(Color::Reset)),
            ])
        })
        .collect();

    f.render_widget(Paragraph::new(lines), inner);
}
