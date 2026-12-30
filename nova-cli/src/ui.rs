//! Drawing. Reads the app state and only writes back what depends on the
//! window size: the scroll limits.

use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::Frame;
use serde_json::Value;

use crate::app::{App, List, Overlay, Tone};
use crate::text::{clean_line, markdown, plain, shorten, width};
use crate::{logo, theme};

/// The message box grows up to this many lines, then scrolls.
const MAX_INPUT_ROWS: usize = 8;
const MARGIN: u16 = 2;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width < 20 || area.height < 6 {
        frame.render_widget("Window too small", area);
        return;
    }
    let (rows, cursor_row, cursor_column) = app.input.layout(usize::from(area.width) - 6);
    let shown = rows
        .len()
        .min(MAX_INPUT_ROWS)
        .min(usize::from(area.height) - 5);
    let [header, body, notice, input, status] = Layout::vertical([
        Constraint::Length(u16::from(!app.chat.messages.is_empty())),
        Constraint::Min(0),
        Constraint::Length(u16::from(app.notice.is_some())),
        Constraint::Length(shown as u16 + 2),
        Constraint::Length(1),
    ])
    .areas(area);

    if app.chat.messages.is_empty() {
        draw_start(frame, body, app.private);
    } else {
        draw_header(frame, header, app);
        draw_transcript(frame, body, app);
    }
    if let Some((tone, text)) = &app.notice {
        let style = match tone {
            Tone::Info => theme::warning(),
            Tone::Error => theme::error(),
        };
        let text = shorten(&clean_line(text), usize::from(notice.width) - 2);
        frame.render_widget(Line::styled(format!(" {text}"), style), notice);
    }
    draw_input(frame, input, app, &rows, cursor_row, cursor_column, shown);
    draw_status(frame, status, app);
    draw_commands(frame, input, app);
    draw_overlay(frame, area, app);
}

fn draw_start(frame: &mut Frame, area: Rect, private: bool) {
    let mut lines = Vec::new();
    // Name, blank line and tip need four rows below the logo.
    if area.height >= logo::HEIGHT + 4 && area.width >= logo::WIDTH {
        lines.extend(logo::lines());
        lines.push(Line::default());
    }
    lines.push(Line::styled(
        "N O V A",
        Style::new().add_modifier(Modifier::BOLD),
    ));
    lines.push(Line::default());
    lines.push(if private {
        Line::styled("Private chat: not saved, no memory", theme::warning())
    } else {
        Line::styled("Type a message, or / for commands", theme::dim())
    });
    let height = (lines.len() as u16).min(area.height);
    let area = Rect {
        y: area.y + (area.height - height) / 2,
        height,
        ..area
    };
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), area);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let title = shorten(
        &clean_line(&app.chat.title),
        usize::from(area.width).saturating_sub(22),
    );
    let private = if app.private { "  private" } else { "" };
    let line = Line::from(vec![
        Span::styled(" ✦ ", Style::new().fg(theme::star())),
        Span::styled("NOVA", Style::new().add_modifier(Modifier::BOLD)),
        Span::styled(private, theme::warning()),
        Span::styled(format!("  {title}"), theme::dim()),
    ]);
    frame.render_widget(line, area);
}

fn transcript(messages: &[Value], columns: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for message in messages {
        let content = message["content"].as_str().unwrap_or("");
        lines.push(Line::default());
        if message["role"] == "assistant" {
            let model = clean_line(message["source"]["model"].as_str().unwrap_or("NOVA"));
            let mut name = vec![Span::styled(
                shorten(&model, columns.saturating_sub(8)),
                theme::accent().add_modifier(Modifier::BOLD),
            )];
            if message["source"]["location"] == "cloud" {
                name.push(Span::styled("  cloud", theme::warning()));
            }
            lines.push(Line::from(name));
            if !content.is_empty() {
                lines.extend(markdown(content, columns));
            } else if message["streaming"] == true {
                lines.push(Line::styled("Thinking…", theme::dim()));
            }
            // File steps can only come from the desktop app for now.
            let steps = message["toolSteps"].as_array().map_or(0, Vec::len);
            if steps > 0 {
                lines.extend(plain(
                    &format!("[{steps} file steps, shown in the desktop app]"),
                    columns,
                    theme::dim(),
                ));
            }
        } else {
            lines.push(Line::styled(
                "You",
                Style::new().add_modifier(Modifier::BOLD),
            ));
            lines.extend(plain(content, columns, Style::default()));
        }
        for notice in message["notices"].as_array().into_iter().flatten() {
            lines.extend(plain(
                notice.as_str().unwrap_or(""),
                columns,
                theme::warning(),
            ));
        }
    }
    lines
}

fn draw_transcript(frame: &mut Frame, area: Rect, app: &mut App) {
    let area = Rect {
        x: area.x + MARGIN,
        width: area.width - MARGIN * 2,
        ..area
    };
    let height = usize::from(area.height);
    let lines = transcript(&app.chat.messages, usize::from(area.width));
    // Stay on the same text while a reply grows below it.
    if app.scroll > 0 {
        app.scroll += lines.len().saturating_sub(app.drawn);
    }
    app.drawn = lines.len();
    app.page = height.saturating_sub(2).max(1);
    app.scroll = app.scroll.min(lines.len().saturating_sub(height));
    let end = lines.len() - app.scroll;
    let start = end.saturating_sub(height);
    frame.render_widget(Text::from(lines[start..end].to_vec()), area);
    if app.scroll > 0 && area.height > 1 {
        let hint = " ↓ newer messages below ";
        let hint_width = (width(hint) as u16).min(area.width);
        let place = Rect {
            x: area.right() - hint_width,
            y: area.bottom() - 1,
            width: hint_width,
            height: 1,
        };
        frame.render_widget(Clear, place);
        frame.render_widget(Line::styled(hint, theme::selected()), place);
    }
}

fn draw_input(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    rows: &[String],
    cursor_row: usize,
    cursor_column: usize,
    shown: usize,
) {
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::dim());
    if app.editing.is_some() {
        block = block.title(" Changing your last message · Esc cancels ");
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let first = (cursor_row + 1).saturating_sub(shown);
    let mut lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(first)
        .take(shown)
        .map(|(index, row)| {
            let mark = if index == 0 { "› " } else { "  " };
            Line::from(vec![
                Span::styled(mark, theme::accent()),
                Span::raw(row.as_str()),
            ])
        })
        .collect();
    if app.input.is_empty() {
        let hint = if app.is_streaming() {
            "Esc to stop"
        } else {
            "Type here. Use \"/\" for commands"
        };
        lines[0].push_span(Span::styled(hint, theme::dim()));
    }
    frame.render_widget(Text::from(lines), inner);
    if app.overlay.is_none() {
        frame.set_cursor_position(Position::new(
            inner.x + 2 + cursor_column as u16,
            inner.y + (cursor_row - first) as u16,
        ));
    }
}

/// 950, 1.2k, 34k, 1.5M
fn short_number(n: u64) -> String {
    let scaled = |value: f64, unit: &str| {
        if value < 9.95 {
            format!("{value:.1}{unit}")
        } else {
            format!("{value:.0}{unit}")
        }
    };
    match n {
        0..=999 => n.to_string(),
        1_000..=999_499 => scaled(n as f64 / 1e3, "k"),
        _ => scaled(n as f64 / 1e6, "M"),
    }
}

fn draw_status(frame: &mut Frame, area: Rect, app: &App) {
    let context = match app.context {
        None => "–".to_string(),
        Some((size, None)) => short_number(size),
        Some((size, Some(limit))) => format!(
            "{} / {} ({}%)",
            short_number(size),
            short_number(limit),
            size * 100 / limit.max(1)
        ),
    };
    let nearly_full = matches!(app.context, Some((size, Some(limit))) if size * 10 >= limit * 9);
    let numbers = vec![
        Span::styled("  Usage: ", theme::dim()),
        Span::raw(format!("{} tokens", short_number(app.used))),
        Span::styled("  Context: ", theme::dim()),
        Span::styled(
            context,
            if nearly_full {
                theme::warning()
            } else {
                Style::default()
            },
        ),
        Span::raw(" "),
    ];
    let taken: usize = numbers.iter().map(|s| width(&s.content)).sum();
    let room = usize::from(area.width).saturating_sub(taken + 8);
    let mut line = vec![Span::styled(" Model: ", theme::dim())];
    match app.model() {
        Some(model) if model.cloud => {
            let place = format!(" via {}", clean_line(&model.provider_label));
            let name = shorten(
                &clean_line(&model.name),
                room.saturating_sub(width(&place)).max(6),
            );
            line.push(Span::raw(name));
            line.push(Span::styled(place, theme::warning()));
        }
        Some(model) => line.push(Span::raw(shorten(&clean_line(&model.name), room.max(6)))),
        None if app.models_loaded => line.push(Span::styled("none", theme::warning())),
        None => line.push(Span::styled("loading…", theme::dim())),
    }
    line.extend(numbers);
    frame.render_widget(Line::from(line), area);
}

/// The commands that match what is typed, just above the message box.
fn draw_commands(frame: &mut Frame, input: Rect, app: &App) {
    let commands = app.matching_commands();
    let height = (commands.len() as u16 + 2).min(input.y);
    if app.overlay.is_some() || commands.is_empty() || height < 3 {
        return;
    }
    let area = Rect {
        x: input.x,
        y: input.y - height,
        width: input.width.min(56),
        height,
    };
    let lines = commands.iter().enumerate().map(|(index, (name, about))| {
        let line = Line::from(vec![
            Span::styled(format!(" {name:<11}"), theme::accent()),
            Span::raw(format!("{about} ")),
        ]);
        if index == app.command {
            line.style(theme::selected())
        } else {
            line
        }
    });
    let lines = scrolled(lines.collect(), app.command, usize::from(height) - 2);
    boxed(frame, area, "", lines);
}

/// The part of a list that keeps the selected row in view.
fn scrolled<T>(rows: Vec<T>, selected: usize, height: usize) -> Vec<T> {
    let first = (selected + 1).saturating_sub(height);
    rows.into_iter().skip(first).take(height).collect()
}

fn boxed(frame: &mut Frame, area: Rect, title: &str, lines: Vec<Line>) {
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::accent());
    if !title.is_empty() {
        block = block.title(format!(" {title} "));
    }
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn centered(area: Rect, columns: u16, rows: u16) -> Rect {
    let columns = columns.min(area.width);
    let rows = rows.min(area.height);
    Rect {
        x: area.x + (area.width - columns) / 2,
        y: area.y + (area.height - rows) / 2,
        width: columns,
        height: rows,
    }
}

fn draw_overlay(frame: &mut Frame, area: Rect, app: &App) {
    match &app.overlay {
        None => {}
        Some(Overlay::Pick {
            list,
            filter,
            selected,
        }) => draw_list(frame, area, app, *list, filter, *selected),
        Some(Overlay::ConfirmCloud { .. }) => {
            let provider = app
                .model()
                .map_or(String::new(), |m| clean_line(&m.provider_label));
            question(
                frame,
                area,
                "Send to the cloud?",
                &format!(
                    "This chat, including its earlier messages, will be sent to {provider} \
                     over the internet. NOVA asks once per chat."
                ),
                "y  Send    n  Cancel",
            );
        }
        Some(Overlay::Memory(id)) => {
            let text = app
                .memories
                .iter()
                .find(|m| &m.id == id)
                .map_or("", |m| m.content.as_str());
            question(
                frame,
                area,
                "Memory",
                text,
                "d  Delete for good    Esc  Back",
            );
        }
        Some(Overlay::Review) => {
            if let Some(memory) = app.suggestions.first() {
                let title = format!("Keep this memory? ({} left)", app.suggestions.len());
                let keys = "y  Keep    n  Drop    Esc  Later";
                question(frame, area, &title, &memory.content, keys);
            }
        }
        Some(Overlay::ConfirmDelete) => question(
            frame,
            area,
            "Delete this chat?",
            &format!(
                "\"{}\" will be deleted for good, here and in the desktop app.",
                clean_line(&app.chat.title)
            ),
            "y  Delete    n  Keep",
        ),
        Some(Overlay::Help) => {
            let keys = [
                ("Enter", "Send"),
                ("Alt+Enter, Ctrl+J", "New line"),
                ("Up, Down, PgUp, PgDn", "Scroll"),
                ("Esc", "Stop the reply"),
                ("Ctrl+C", "Stop, clear, then quit"),
            ];
            let row = |(name, about): (&str, &str)| {
                Line::from(vec![
                    Span::styled(format!(" {name:<22}"), theme::accent()),
                    Span::raw(about.to_string()),
                ])
            };
            let mut lines: Vec<Line> = keys.into_iter().map(row).collect();
            lines.push(Line::default());
            lines.push(Line::raw(" Type / to see every command."));
            lines.push(Line::raw(
                " Start with a space to send a message that begins with /.",
            ));
            lines.push(Line::default());
            lines.push(Line::styled(" Any key closes this", theme::dim()));
            let height = lines.len() as u16 + 2;
            boxed(frame, centered(area, 64, height), "Help", lines);
        }
    }
}

fn question(frame: &mut Frame, area: Rect, title: &str, text: &str, keys: &str) {
    let columns = area.width.min(60);
    let mut lines = plain(text, usize::from(columns) - 4, Style::default());
    // Long text must not push the keys out of the window.
    let room = usize::from(area.height).saturating_sub(4).max(1);
    if lines.len() > room {
        lines.truncate(room);
        lines[room - 1] = Line::styled("…", theme::dim());
    }
    lines.push(Line::default());
    lines.push(Line::styled(keys.to_string(), theme::accent()));
    for line in &mut lines {
        line.spans.insert(0, Span::raw(" "));
    }
    let rows = lines.len() as u16 + 2;
    boxed(frame, centered(area, columns, rows), title, lines);
}

fn draw_list(frame: &mut Frame, area: Rect, app: &App, list: List, filter: &str, selected: usize) {
    let rows = app.rows(list, filter);
    let place = centered(area, 76, area.height.saturating_sub(4).clamp(6, 24));
    let columns = usize::from(place.width) - 4;
    let height = usize::from(place.height) - 4;
    let mut lines = vec![
        Line::from(vec![
            Span::styled(" Find: ", theme::dim()),
            Span::raw(shorten(&clean_line(filter), columns.saturating_sub(8))),
            Span::styled("▏", theme::accent()),
        ]),
        Line::default(),
    ];
    if rows.is_empty() {
        let text = match list {
            _ if !filter.is_empty() => "Nothing matches.",
            List::Models if !app.models_loaded => "Loading…",
            List::Models => "No models. Start Ollama, or add a cloud provider in the desktop app.",
            List::Chats if !app.saving => "Saving chats is turned off in the desktop app.",
            List::Chats | List::Found => "No saved chats yet.",
            List::Memories if !app.memories_loaded => "Loading…",
            List::Memories => "No memories yet. Add one with /remember.",
        };
        for mut line in plain(text, columns, theme::dim()) {
            line.spans.insert(0, Span::raw(" "));
            lines.push(line);
        }
    }
    let rows: Vec<Line> = rows
        .iter()
        .enumerate()
        .map(|(index, (_, text, note))| {
            let note = shorten(note, columns / 2);
            let text = shorten(text, columns.saturating_sub(width(&note) + 2));
            let gap = columns.saturating_sub(width(&text) + width(&note));
            let line = Line::from(vec![
                Span::raw(format!(" {text}{}", " ".repeat(gap))),
                Span::styled(format!("{note} "), theme::dim()),
            ]);
            if index == selected {
                line.style(theme::selected())
            } else {
                line
            }
        })
        .collect();
    lines.extend(scrolled(rows, selected, height));
    let title = match list {
        List::Models => "Switch model",
        List::Chats => "Saved chats",
        List::Found => "Chats that match",
        List::Memories => "Memories",
    };
    boxed(frame, place, title, lines);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{ready, say};
    use crate::client::{ChatSummary, Reply};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn screen(app: &mut App, columns: u16, rows: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(columns, rows)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().to_string()
    }

    #[test]
    fn the_start_screen_has_the_logo_and_status() {
        let mut app = ready();
        let text = screen(&mut app, 80, 30);
        for part in [
            "█",
            "N O V A",
            "for commands",
            "Model: qwen3.5",
            "Usage: 0 tokens",
        ] {
            assert!(text.contains(part), "{part} missing in\n{text}");
        }
        assert!(
            !screen(&mut app, 80, 14).contains('█'),
            "no room for the logo"
        );
    }

    #[test]
    fn no_window_size_panics() {
        let mut app = ready();
        app.on_chats(Ok((
            true,
            vec![ChatSummary {
                id: "c1".into(),
                title: "En lång titel 日本語 \x1b[2J".into(),
                updated_at: 0,
            }],
        )));
        say(
            &mut app,
            "hello there, this is a longer line\nwith two rows",
        );
        app.on_reply(1, Reply::Text("# Hi\n```\ncode\n```\n".repeat(20)));
        app.info("a notice");
        app.suggestions = vec![crate::client::Memory {
            id: "s".into(),
            content: "long text ".repeat(300),
            category: "notes".into(),
        }];
        for overlay in 0..10 {
            app.overlay = match overlay {
                0 => None,
                1 => Some(Overlay::Help),
                2 => Some(Overlay::ConfirmCloud { retry: false }),
                3 => Some(Overlay::ConfirmDelete),
                4 => Some(Overlay::Memory("gone".into())),
                5 => Some(Overlay::Review),
                n => Some(Overlay::Pick {
                    list: [List::Models, List::Chats, List::Found, List::Memories][n - 6],
                    filter: String::new(),
                    selected: 0,
                }),
            };
            for columns in [1, 19, 20, 21, 40, 80, 200] {
                for rows in [1, 5, 6, 7, 10, 24, 60] {
                    let text = screen(&mut app, columns, rows);
                    assert!(!text.contains('\x1b'));
                }
            }
        }
        app.overlay = None;
        app.input.set("/");
        for rows in 1..30 {
            screen(&mut app, 30, rows);
        }
        app.input.set(&"long ".repeat(200));
        for rows in 1..30 {
            screen(&mut app, 30, rows);
        }
    }

    #[test]
    fn scrolling_stays_put_while_a_reply_grows() {
        let mut app = ready();
        say(&mut app, "hi");
        let text: String = (1..=50).map(|n| format!("row {n}\n")).collect();
        app.on_reply(1, Reply::Text(text));
        assert!(screen(&mut app, 60, 20).contains("row 50"));
        app.scroll = 20;
        let before = screen(&mut app, 60, 20);
        assert!(before.contains("newer messages below"));
        app.on_reply(1, Reply::Text("row 51\nrow 52\n".into()));
        assert_eq!(screen(&mut app, 60, 20), before);
        app.scroll = 9999;
        assert!(screen(&mut app, 60, 20).contains("You"));
    }

    #[test]
    fn numbers_are_short() {
        for (n, text) in [
            (0, "0"),
            (999, "999"),
            (1234, "1.2k"),
            (9960, "10k"),
            (34_400, "34k"),
            (999_600, "1.0M"),
        ] {
            assert_eq!(short_number(n), text);
        }
    }
}
