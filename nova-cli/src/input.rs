//! The message box: a small multi-line text editor.

use unicode_width::UnicodeWidthChar;

#[derive(Default)]
pub struct Input {
    chars: Vec<char>,
    cursor: usize,
}

impl Input {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn set(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
    }

    pub fn clear(&mut self) {
        self.set("");
    }

    pub fn insert(&mut self, text: &str) {
        for c in text.chars() {
            self.chars.insert(self.cursor, c);
            self.cursor += 1;
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    pub fn word_left(&mut self) {
        while self.cursor > 0 && self.chars[self.cursor - 1].is_whitespace() {
            self.cursor -= 1;
        }
        while self.cursor > 0 && !self.chars[self.cursor - 1].is_whitespace() {
            self.cursor -= 1;
        }
    }

    pub fn word_right(&mut self) {
        while self.cursor < self.chars.len() && self.chars[self.cursor].is_whitespace() {
            self.cursor += 1;
        }
        while self.cursor < self.chars.len() && !self.chars[self.cursor].is_whitespace() {
            self.cursor += 1;
        }
    }

    pub fn home(&mut self) {
        while self.cursor > 0 && self.chars[self.cursor - 1] != '\n' {
            self.cursor -= 1;
        }
    }

    pub fn end(&mut self) {
        while self.cursor < self.chars.len() && self.chars[self.cursor] != '\n' {
            self.cursor += 1;
        }
    }

    pub fn delete_word(&mut self) {
        let end = self.cursor;
        self.word_left();
        self.chars.drain(self.cursor..end);
    }

    /// The text split into rows of `width` columns, and the cursor's row and
    /// column. Unlike replies, it breaks anywhere so the cursor stays exact.
    pub fn layout(&self, width: usize) -> (Vec<String>, usize, usize) {
        let width = width.max(2);
        let mut rows = vec![String::new()];
        let mut column = 0;
        let mut at = (0, 0);
        for (index, c) in self.chars.iter().enumerate() {
            let w = c.width().unwrap_or(0);
            if *c != '\n' && column + w > width {
                rows.push(String::new());
                column = 0;
            }
            if index == self.cursor {
                at = (rows.len() - 1, column);
            }
            if *c == '\n' {
                rows.push(String::new());
                column = 0;
            } else {
                rows.last_mut().expect("one row").push(*c);
                column += w;
            }
        }
        if self.cursor == self.chars.len() {
            if column >= width {
                rows.push(String::new());
                column = 0;
            }
            at = (rows.len() - 1, column);
        }
        (rows, at.0, at.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_by_character_and_word() {
        let mut input = Input::default();
        input.insert("hej på dig");
        input.delete_word();
        assert_eq!(input.text(), "hej på ");
        input.word_left();
        input.insert("d");
        input.delete();
        assert_eq!(input.text(), "hej då ");
        input.home();
        input.backspace();
        input.right();
        input.backspace();
        assert_eq!(input.text(), "ej då ");
    }

    #[test]
    fn cursor_follows_wrapping_and_newlines() {
        let mut input = Input::default();
        input.insert("abcd");
        assert_eq!(input.layout(4), (vec!["abcd".into(), "".into()], 1, 0));
        input.insert("e\nf");
        let (rows, row, column) = input.layout(4);
        assert_eq!(rows, ["abcd", "e", "f"]);
        assert_eq!((row, column), (2, 1));
        input.home();
        assert_eq!(input.layout(4).2, 0);
        input.left();
        assert_eq!((input.layout(4).1, input.layout(4).2), (1, 1));
    }
}
