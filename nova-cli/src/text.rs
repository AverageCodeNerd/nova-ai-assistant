//! Turning untrusted text into styled, wrapped terminal lines.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

use crate::theme;

/// Drop control characters, so text from a model, a file or the clipboard can
/// never send escape codes to the terminal. Bidirectional overrides go too:
/// they can make a line read differently from what it says.
pub fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "    ")
        .chars()
        .filter(|c| *c == '\n' || !(c.is_control() || is_bidi_control(*c)))
        .collect()
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// `clean` for text that must stay on one line, such as titles.
pub fn clean_line(text: &str) -> String {
    clean(text).replace('\n', " ")
}

pub fn width(text: &str) -> usize {
    text.chars().map(|c| c.width().unwrap_or(0)).sum()
}

/// Shorten to `max` columns, ending in `…` when something was cut.
pub fn shorten(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > max {
            break;
        }
        used += w;
        out.push(c);
    }
    if max > 0 {
        out.push('…');
    }
    out
}

type Styled = Vec<(char, Style)>;

fn styled(text: &str, style: Style) -> Styled {
    text.chars().map(|c| (c, style)).collect()
}

fn to_line(chars: &[(char, Style)]) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (c, style) in chars {
        match spans.last_mut() {
            Some(span) if span.style == *style => span.content.to_mut().push(*c),
            _ => spans.push(Span::styled(c.to_string(), *style)),
        }
    }
    Line::from(spans)
}

/// Wrap at spaces where possible; words longer than a line are split.
fn wrap(chars: &[(char, Style)], max: usize) -> Vec<Line<'static>> {
    let max = max.max(2);
    let mut lines = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut used = 0;
        let mut end = start;
        let mut last_space = None;
        while end < chars.len() {
            let w = chars[end].0.width().unwrap_or(0);
            if used + w > max {
                break;
            }
            if chars[end].0 == ' ' {
                last_space = Some(end);
            }
            used += w;
            end += 1;
        }
        if end == chars.len() {
            lines.push(to_line(&chars[start..]));
            break;
        }
        if chars[end].0 == ' ' {
            lines.push(to_line(&chars[start..end]));
            start = end + 1;
        } else if let Some(space) = last_space.filter(|s| *s > start) {
            lines.push(to_line(&chars[start..space]));
            start = space + 1;
        } else {
            lines.push(to_line(&chars[start..end]));
            start = end;
        }
    }
    if lines.is_empty() {
        lines.push(Line::default());
    }
    lines
}

/// Plain text, wrapped.
pub fn plain(text: &str, max: usize, style: Style) -> Vec<Line<'static>> {
    clean(text)
        .split('\n')
        .flat_map(|line| wrap(&styled(line, style), max))
        .collect()
}

/// The parts of Markdown that help in a terminal: headings, bullets, bold,
/// inline code and code blocks. Everything else is shown as written.
pub fn markdown(text: &str, max: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut in_code = false;
    for line in clean(text).trim_end().split('\n') {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            let label = line.trim_start().trim_start_matches('`').trim();
            if in_code && !label.is_empty() {
                lines.push(Line::styled(
                    format!("  {}", shorten(label, max)),
                    theme::dim(),
                ));
            }
            continue;
        }
        if in_code {
            for part in wrap(&styled(line, theme::code()), max.saturating_sub(2)) {
                let mut spans = vec![Span::styled("│ ", theme::dim())];
                spans.extend(part.spans);
                lines.push(Line::from(spans));
            }
            continue;
        }
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            let style = theme::accent().add_modifier(Modifier::BOLD);
            lines.extend(wrap(&inline(line[hashes..].trim(), style), max));
            continue;
        }
        let body = line.trim_start();
        let indent = line.len() - body.len();
        let bullet = body.strip_prefix("- ").or_else(|| body.strip_prefix("* "));
        let mut chars = styled(&" ".repeat(indent), Style::default());
        match bullet {
            Some(rest) => {
                chars.extend(styled("• ", theme::accent()));
                chars.extend(inline(rest, Style::default()));
            }
            None => chars.extend(inline(body, Style::default())),
        }
        lines.extend(wrap(&chars, max));
    }
    lines
}

fn inline(text: &str, base: Style) -> Styled {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(end) = rest.strip_prefix('`').and_then(|r| r.find('`')) {
            out.extend(styled(&rest[1..=end], theme::code()));
            rest = &rest[end + 2..];
        } else if let Some(end) = rest
            .strip_prefix("**")
            .and_then(|r| r.find("**"))
            .filter(|end| *end > 0)
        {
            out.extend(styled(&rest[2..end + 2], base.add_modifier(Modifier::BOLD)));
            rest = &rest[end + 4..];
        } else {
            let c = rest.chars().next().expect("not empty");
            out.push((c, base));
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn escape_codes_never_survive() {
        let nasty = "a\x1b[2J\x1b]0;title\x07b\u{9b}31m\r\nc\td\u{202e}e";
        let safe = clean(nasty);
        assert_eq!(safe, "a[2J]0;titleb31m\nc    de");
        assert!(texts(&markdown(nasty, 80))
            .iter()
            .all(|l| !l.contains('\x1b')));
        assert_eq!(clean_line("one\ntwo"), "one two");
    }

    #[test]
    fn wraps_at_words_and_splits_long_ones() {
        assert_eq!(
            texts(&plain("one two three", 8, Style::default())),
            ["one two", "three"]
        );
        assert_eq!(
            texts(&plain("abcdefghij", 4, Style::default())),
            ["abcd", "efgh", "ij"]
        );
        assert_eq!(texts(&plain("a\n\nb", 4, Style::default())), ["a", "", "b"]);
        // Wide characters take two columns.
        assert_eq!(texts(&plain("日本語", 4, Style::default())), ["日本", "語"]);
    }

    #[test]
    fn markdown_keeps_code_and_styles_the_rest() {
        let lines = markdown(
            "# Title\n- **bold** `x`\n```rust\nlet a = \"**no**\";\n```\nå `open",
            40,
        );
        assert_eq!(
            texts(&lines),
            [
                "Title",
                "• bold x",
                "  rust",
                "│ let a = \"**no**\";",
                "å `open"
            ]
        );
        assert!(lines[1]
            .spans
            .iter()
            .any(|s| s.content == "bold" && s.style.add_modifier.contains(Modifier::BOLD)));
    }

    #[test]
    fn shortens_by_columns() {
        assert_eq!(shorten("hello", 5), "hello");
        assert_eq!(shorten("hello", 4), "hel…");
        assert_eq!(shorten("日本語", 4), "日…");
        assert_eq!(shorten("hello", 0), "");
    }
}
