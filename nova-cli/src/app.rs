//! What the terminal app knows and how it reacts. No input or output happens
//! here: `on_key` and friends return the actions `main` should carry out.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::client::{ChatSummary, Memory, Model, Reply, SavedChat};
use crate::export;
use crate::input::Input;
use crate::text::{clean, clean_line};

const NEW_CHAT_TITLE: &str = "New conversation";
/// The engine refuses longer titles.
const MAX_TITLE: usize = 200;

pub const COMMANDS: [(&str, &str); 16] = [
    ("/model", "Switch model"),
    ("/new", "Start a new chat"),
    ("/private", "Start a chat that is not saved"),
    ("/chats", "Open a saved chat"),
    ("/search", "Search inside saved chats: /search words"),
    ("/retry", "Get a new answer to your last message"),
    ("/edit", "Change your last message"),
    ("/copy", "Copy the last answer"),
    ("/export", "Save this chat as a Markdown file"),
    ("/rename", "Rename this chat: /rename New name"),
    ("/delete", "Delete this chat"),
    ("/remember", "Save a memory: /remember I like tea"),
    ("/memories", "See and delete saved memories"),
    ("/review", "Keep or drop suggested memories"),
    ("/help", "Show keys and commands"),
    ("/quit", "Close NOVA"),
];

/// Commands that do nothing without text after them.
const NEEDS_TEXT: [&str; 3] = ["/search", "/rename", "/remember"];

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    LoadModels,
    LoadChats,
    Open(String),
    Save(String, SavedChat),
    Delete(String),
    RememberModel(String),
    Search(String),
    Copy(String),
    /// File name to use, and what to write.
    Export(String, String),
    Remember(String),
    LoadMemories,
    Forget(String),
    LoadSuggestions,
    /// Keep (or drop) a suggested memory.
    Review(String, bool),
    /// Ask `model` for a reply. The number tells replies apart.
    Send {
        number: u64,
        model: String,
        messages: Value,
        use_memory: bool,
    },
    Cancel,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
    Info,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum List {
    Models,
    Chats,
    /// Results of `/search`.
    Found,
    Memories,
}

#[derive(Debug, PartialEq)]
pub enum Overlay {
    Pick {
        list: List,
        filter: String,
        selected: usize,
    },
    /// Also remembers whether this is for `/retry`.
    ConfirmCloud {
        retry: bool,
    },
    ConfirmDelete,
    /// One saved memory in full, by id.
    Memory(String),
    /// The first of `suggestions`.
    Review,
    Help,
}

pub struct App {
    pub id: String,
    pub chat: SavedChat,
    pub input: Input,
    pub overlay: Option<Overlay>,
    /// Selected row in the list of commands above the message box.
    pub command: usize,
    pub notice: Option<(Tone, String)>,
    pub models: Vec<Model>,
    pub models_loaded: bool,
    model: Option<String>,
    pub chats: Vec<ChatSummary>,
    pub saving: bool,
    pub found: Vec<ChatSummary>,
    pub memories: Vec<Memory>,
    pub memories_loaded: bool,
    pub suggestions: Vec<Memory>,
    /// This chat is not saved and doesn't use memory.
    pub private: bool,
    /// The message `/edit` will replace, by position.
    pub editing: Option<usize>,
    /// The reply being written.
    streaming: Option<u64>,
    last_reply: u64,
    /// Tokens used since the app was opened.
    pub used: u64,
    /// Size of the last request and reply, and the limit when known.
    pub context: Option<(u64, Option<u64>)>,
    /// Lines scrolled up from the newest.
    pub scroll: usize,
    /// Lines in the transcript when last drawn.
    pub drawn: usize,
    pub page: usize,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn new_id() -> String {
    format!("c{}", now())
}

/// Same rule as the desktop app: the first line, at most 40 characters.
fn title_from(text: &str) -> String {
    let line: String = text
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(40)
        .collect();
    match line.trim() {
        "" => NEW_CHAT_TITLE.to_string(),
        title => title.to_string(),
    }
}

impl App {
    pub fn new(model: Option<String>) -> Self {
        Self {
            id: new_id(),
            chat: SavedChat {
                title: NEW_CHAT_TITLE.to_string(),
                ..SavedChat::default()
            },
            input: Input::default(),
            overlay: None,
            command: 0,
            notice: None,
            models: Vec::new(),
            models_loaded: false,
            model,
            chats: Vec::new(),
            saving: true,
            found: Vec::new(),
            memories: Vec::new(),
            memories_loaded: false,
            suggestions: Vec::new(),
            private: false,
            editing: None,
            streaming: None,
            last_reply: 0,
            used: 0,
            context: None,
            scroll: 0,
            drawn: 0,
            page: 10,
        }
    }

    pub fn model(&self) -> Option<&Model> {
        self.models
            .iter()
            .find(|m| Some(&m.id) == self.model.as_ref())
    }

    pub fn is_streaming(&self) -> bool {
        self.streaming.is_some()
    }

    pub fn info(&mut self, text: impl Into<String>) {
        self.notice = Some((Tone::Info, text.into()));
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.notice = Some((Tone::Error, text.into()));
    }

    /// Commands matching what is typed, while it is still a command name.
    pub fn matching_commands(&self) -> Vec<(&'static str, &'static str)> {
        let text = self.input.text();
        if !text.starts_with('/') || text.contains(char::is_whitespace) {
            return Vec::new();
        }
        COMMANDS
            .into_iter()
            .filter(|(name, _)| name.starts_with(&text.to_lowercase()))
            .collect()
    }

    /// Rows of an open list: id, text, and a note shown beside it.
    pub fn rows(&self, list: List, filter: &str) -> Vec<(String, String, String)> {
        let words: Vec<String> = filter
            .to_lowercase()
            .split_whitespace()
            .map(String::from)
            .collect();
        let rows: Vec<(String, String, String)> = match list {
            List::Models => self
                .models
                .iter()
                .map(|m| {
                    let place = if m.cloud {
                        format!("{} (cloud)", m.provider_label)
                    } else {
                        "this computer".to_string()
                    };
                    (m.id.clone(), clean_line(&m.name), clean_line(&place))
                })
                .collect(),
            List::Chats => self.chats.iter().map(chat_row).collect(),
            List::Found => self.found.iter().map(chat_row).collect(),
            List::Memories => self
                .memories
                .iter()
                .map(|m| {
                    (
                        m.id.clone(),
                        clean_line(&m.content),
                        clean_line(&m.category),
                    )
                })
                .collect(),
        };
        rows.into_iter()
            .filter(|(_, text, note)| {
                let text = format!("{text} {note}").to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect()
    }

    // ---- results from the engine ----

    pub fn on_models(&mut self, result: Result<Vec<Model>, String>) {
        self.models_loaded = true;
        match result {
            Ok(models) => {
                let wanted = self.model.take();
                self.models = models;
                let found = wanted
                    .as_ref()
                    .filter(|w| self.models.iter().any(|m| &m.id == *w));
                if let (None, Some(name)) = (found, &wanted) {
                    self.info(format!("{} is not available.", clean_line(name)));
                }
                // Never fall back to a cloud model on our own.
                self.model = found
                    .cloned()
                    .or_else(|| self.models.iter().find(|m| !m.cloud).map(|m| m.id.clone()));
            }
            Err(error) => self.error(format!("Models could not be loaded: {error}")),
        }
    }

    pub fn on_chats(&mut self, result: Result<(bool, Vec<ChatSummary>), String>) {
        match result {
            Ok((saving, chats)) => {
                self.saving = saving;
                self.chats = chats;
            }
            Err(error) => self.error(format!("Saved chats could not be loaded: {error}")),
        }
    }

    pub fn on_opened(&mut self, id: String, result: Result<SavedChat, String>) {
        // A message was sent before the chat had loaded: stay with that one.
        if self.is_streaming() {
            return;
        }
        match result {
            Ok(chat) => {
                self.id = id;
                self.chat = chat;
                self.private = false;
                self.editing = None;
                self.scroll = 0;
                self.context = None;
                self.notice = None;
            }
            Err(error) => self.error(format!("The chat could not be opened: {error}")),
        }
    }

    pub fn on_saved(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.error(format!("This chat could not be saved: {error}"));
        }
    }

    pub fn on_found(&mut self, query: &str, result: Result<Vec<ChatSummary>, String>) {
        match result {
            Ok(chats) if chats.is_empty() => {
                self.info(format!("No saved chat contains \"{query}\"."));
            }
            Ok(chats) => {
                self.found = chats;
                // Don't open over something the user went on to do.
                if self.overlay.is_none() {
                    self.open_list(List::Found);
                }
            }
            Err(error) => self.error(format!("Searching failed: {error}")),
        }
    }

    pub fn on_memories(&mut self, result: Result<Vec<Memory>, String>) {
        self.memories_loaded = true;
        match result {
            Ok(memories) => self.memories = memories,
            Err(error) => self.error(format!("Memories could not be loaded: {error}")),
        }
    }

    pub fn on_suggestions(&mut self, result: Result<Vec<Memory>, String>) {
        match result {
            Ok(list) if list.is_empty() => self.info("No suggested memories to review."),
            Ok(list) => {
                self.suggestions = list;
                if self.overlay.is_none() {
                    self.overlay = Some(Overlay::Review);
                }
            }
            Err(error) => self.error(format!("Suggestions could not be loaded: {error}")),
        }
    }

    /// Report how something went that only needs a line of text.
    pub fn on_done(&mut self, result: Result<String, String>) {
        match result {
            Ok(text) => self.info(text),
            Err(text) => self.error(text),
        }
    }

    pub fn on_reply(&mut self, number: u64, reply: Reply) -> Vec<Action> {
        // Arrives after the reply itself is finished.
        if let (Reply::MemoriesPending(count), true) = (&reply, number == self.last_reply) {
            let what = if *count == 1 { "memory" } else { "memories" };
            self.info(format!(
                "{count} suggested {what}. Type /review to keep or drop them."
            ));
            return Vec::new();
        }
        if self.streaming != Some(number) {
            return Vec::new();
        }
        match reply {
            Reply::Text(text) => {
                if let Some(message) = self.chat.messages.last_mut() {
                    let all = message["content"].as_str().unwrap_or("").to_string() + &text;
                    message["content"] = all.into();
                }
                Vec::new()
            }
            Reply::Notice(text) => {
                self.add_message_notice(text);
                Vec::new()
            }
            Reply::Done(usage) => {
                if let Some(usage) = usage {
                    let total = usage.input_tokens + usage.output_tokens;
                    self.used += total;
                    let limit = usage
                        .context_length
                        .or_else(|| self.model().and_then(|m| m.context_length));
                    self.context = Some((total, limit));
                }
                if self.last_content().trim().is_empty() {
                    self.add_message_notice("The model sent an empty reply.".into());
                }
                self.finish()
            }
            Reply::Error(error) => {
                self.add_message_notice(format!("Error: {error}"));
                self.finish()
            }
            Reply::End => {
                self.add_message_notice("The reply ended early.".into());
                self.finish()
            }
            Reply::MemoriesPending(_) => Vec::new(),
        }
    }

    fn last_content(&self) -> &str {
        self.chat
            .messages
            .last()
            .and_then(|m| m["content"].as_str())
            .unwrap_or("")
    }

    fn add_message_notice(&mut self, text: String) {
        if let Some(message) = self.chat.messages.last_mut() {
            match message["notices"].as_array_mut() {
                Some(notices) => notices.push(text.into()),
                None => message["notices"] = json!([text]),
            }
        }
    }

    fn finish(&mut self) -> Vec<Action> {
        self.streaming = None;
        self.chat.updated_at = now();
        if let Some(message) = self.chat.messages.last_mut() {
            message["streaming"] = false.into();
        }
        self.save()
    }

    fn save(&self) -> Vec<Action> {
        if !self.saving || self.private || self.chat.messages.is_empty() {
            return Vec::new();
        }
        let mut chat = self.chat.clone();
        for message in &mut chat.messages {
            if message["streaming"] == true {
                message["streaming"] = false.into();
            }
        }
        vec![Action::Save(self.id.clone(), chat)]
    }

    // ---- input ----

    pub fn on_paste(&mut self, text: &str) {
        match &mut self.overlay {
            Some(Overlay::Pick {
                filter, selected, ..
            }) => {
                filter.push_str(&clean_line(text));
                *selected = 0;
            }
            Some(_) => {}
            None => self.input.insert(&clean(text)),
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if ctrl && key.code == KeyCode::Char('c') {
            return self.interrupt();
        }
        if self.overlay.is_some() {
            return self.on_overlay_key(key);
        }
        self.notice = None;
        let commands = self.matching_commands();
        match key.code {
            KeyCode::Char('d') if ctrl && self.input.is_empty() => return self.quit(),
            KeyCode::Char('j') if ctrl => self.input.insert("\n"),
            KeyCode::Char('a') if ctrl => self.input.home(),
            KeyCode::Char('e') if ctrl => self.input.end(),
            KeyCode::Char('u') if ctrl => self.input.clear(),
            KeyCode::Char('w') if ctrl => self.input.delete_word(),
            KeyCode::Enter if alt || key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.input.insert("\n")
            }
            KeyCode::Enter => {
                if let Some((name, _)) = commands.get(self.command) {
                    if NEEDS_TEXT.contains(name) {
                        self.input.set(&format!("{name} "));
                        self.command = 0;
                        return Vec::new();
                    }
                    self.input.set(name);
                }
                self.command = 0;
                return self.submit();
            }
            KeyCode::Tab => {
                if let Some((name, _)) = commands.get(self.command) {
                    self.input.set(&format!("{name} "));
                }
            }
            KeyCode::Up if !commands.is_empty() => {
                self.command = self.command.checked_sub(1).unwrap_or(commands.len() - 1);
                return Vec::new();
            }
            KeyCode::Down if !commands.is_empty() => {
                self.command = (self.command + 1) % commands.len();
                return Vec::new();
            }
            KeyCode::Esc if self.is_streaming() => return self.stop(),
            KeyCode::Esc if !commands.is_empty() || self.editing.is_some() => {
                self.editing = None;
                self.input.clear();
            }
            // Many terminals send arrow keys for the mouse wheel here.
            KeyCode::Up => self.scroll += 1,
            KeyCode::Down => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::PageUp => self.scroll += self.page,
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(self.page),
            KeyCode::Left if ctrl => self.input.word_left(),
            KeyCode::Right if ctrl => self.input.word_right(),
            KeyCode::Left => self.input.left(),
            KeyCode::Right => self.input.right(),
            KeyCode::Home => self.input.home(),
            KeyCode::End => self.input.end(),
            KeyCode::Backspace if alt || ctrl => self.input.delete_word(),
            KeyCode::Backspace => self.input.backspace(),
            KeyCode::Delete => self.input.delete(),
            // AltGr arrives as Ctrl+Alt on Windows and types a character.
            KeyCode::Char(c) if ctrl == alt => self.input.insert(&clean(&c.to_string())),
            _ => {}
        }
        self.command = 0;
        Vec::new()
    }

    /// Ctrl+C: stop the reply, else clear the message, else quit.
    fn interrupt(&mut self) -> Vec<Action> {
        if self.is_streaming() {
            self.stop()
        } else if self.overlay.take().is_some() {
            Vec::new()
        } else if !self.input.is_empty() || self.editing.is_some() {
            self.editing = None;
            self.input.clear();
            Vec::new()
        } else {
            self.quit()
        }
    }

    pub fn quit(&mut self) -> Vec<Action> {
        let mut actions = if self.is_streaming() {
            self.stop()
        } else {
            Vec::new()
        };
        actions.push(Action::Quit);
        actions
    }

    fn stop(&mut self) -> Vec<Action> {
        self.add_message_notice("Stopped.".into());
        let mut actions = vec![Action::Cancel];
        actions.extend(self.finish());
        actions
    }

    fn on_overlay_key(&mut self, key: KeyEvent) -> Vec<Action> {
        match self.overlay.take() {
            Some(Overlay::Pick {
                list,
                mut filter,
                mut selected,
            }) => {
                let rows = self.rows(list, &filter);
                let plain = !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
                match key.code {
                    KeyCode::Esc => return Vec::new(),
                    KeyCode::Enter => {
                        return match rows.into_iter().nth(selected) {
                            Some((id, _, _)) => self.pick(list, id),
                            None => Vec::new(),
                        }
                    }
                    KeyCode::Up => {
                        selected = selected
                            .checked_sub(1)
                            .unwrap_or(rows.len().saturating_sub(1))
                    }
                    KeyCode::Down => selected = (selected + 1) % rows.len().max(1),
                    KeyCode::PageUp => selected = selected.saturating_sub(10),
                    KeyCode::PageDown => {
                        selected = (selected + 10).min(rows.len().saturating_sub(1))
                    }
                    KeyCode::Backspace => {
                        filter.pop();
                        selected = 0;
                    }
                    KeyCode::Char(c) if plain => {
                        filter.push(c);
                        selected = 0;
                    }
                    _ => {}
                }
                self.overlay = Some(Overlay::Pick {
                    list,
                    filter,
                    selected,
                });
                Vec::new()
            }
            Some(Overlay::Memory(id)) => match key.code {
                KeyCode::Char('d' | 'D') => vec![Action::Forget(id)],
                KeyCode::Esc => {
                    self.open_list(List::Memories);
                    Vec::new()
                }
                _ => {
                    self.overlay = Some(Overlay::Memory(id));
                    Vec::new()
                }
            },
            Some(Overlay::Review) => {
                let keep = match key.code {
                    KeyCode::Char('y' | 'Y') => true,
                    KeyCode::Char('n' | 'N') => false,
                    KeyCode::Esc => return Vec::new(),
                    _ => {
                        self.overlay = Some(Overlay::Review);
                        return Vec::new();
                    }
                };
                if self.suggestions.is_empty() {
                    return Vec::new();
                }
                let id = self.suggestions.remove(0).id;
                if !self.suggestions.is_empty() {
                    self.overlay = Some(Overlay::Review);
                }
                vec![Action::Review(id, keep)]
            }
            Some(question @ (Overlay::ConfirmCloud { .. } | Overlay::ConfirmDelete)) => {
                match key.code {
                    KeyCode::Char('y' | 'Y') if question != Overlay::ConfirmDelete => {
                        if let Some(provider) = self.model().map(|m| m.provider.clone()) {
                            self.chat.cloud_confirmed.push(provider);
                        }
                        if question == (Overlay::ConfirmCloud { retry: true }) {
                            self.retry()
                        } else {
                            self.submit()
                        }
                    }
                    KeyCode::Char('y' | 'Y') => {
                        let id = self.id.clone();
                        self.new_chat(false);
                        self.info("Chat deleted.");
                        vec![Action::Delete(id)]
                    }
                    // Enter alone must not agree to anything.
                    KeyCode::Char('n' | 'N') | KeyCode::Esc => Vec::new(),
                    _ => {
                        self.overlay = Some(question);
                        Vec::new()
                    }
                }
            }
            Some(Overlay::Help) | None => Vec::new(),
        }
    }

    fn pick(&mut self, list: List, id: String) -> Vec<Action> {
        match list {
            List::Models => {
                self.model = Some(id.clone());
                self.context = None;
                vec![Action::RememberModel(id)]
            }
            List::Chats | List::Found => vec![Action::Open(id)],
            List::Memories => {
                self.overlay = Some(Overlay::Memory(id));
                Vec::new()
            }
        }
    }

    fn open_list(&mut self, list: List) {
        self.overlay = Some(Overlay::Pick {
            list,
            filter: String::new(),
            selected: 0,
        });
    }

    fn new_chat(&mut self, private: bool) {
        self.id = new_id();
        self.private = private;
        self.editing = None;
        self.chat = SavedChat {
            title: NEW_CHAT_TITLE.to_string(),
            ..SavedChat::default()
        };
        self.context = None;
        self.scroll = 0;
    }

    fn submit(&mut self) -> Vec<Action> {
        let text = self.input.text().trim().to_string();
        if text.is_empty() {
            return Vec::new();
        }
        // A leading space sends a message that starts with a slash.
        if self.input.text().starts_with('/') {
            return self.run_command(&text);
        }
        let Some(model) = self.ready_model(false) else {
            return Vec::new();
        };
        if let Some(position) = self.editing.take() {
            self.chat.messages.truncate(position);
        }
        self.input.clear();
        self.send(model, text)
    }

    /// The model to send to, unless something must happen first.
    fn ready_model(&mut self, retry: bool) -> Option<Model> {
        if self.is_streaming() {
            self.info("NOVA is still replying. Press Esc to stop it.");
            return None;
        }
        let Some(model) = self.model().cloned() else {
            self.error(if self.models_loaded {
                "No model to chat with. Is Ollama running? Try /model."
            } else {
                "Models are still loading."
            });
            return None;
        };
        if model.cloud && !self.chat.cloud_confirmed.contains(&model.provider) {
            self.overlay = Some(Overlay::ConfirmCloud { retry });
            return None;
        }
        Some(model)
    }

    /// Position and text of the user's last message.
    fn last_question(&self) -> Option<(usize, String)> {
        let position = self
            .chat
            .messages
            .iter()
            .rposition(|m| m["role"] == "user")?;
        let text = self.chat.messages[position]["content"].as_str()?;
        Some((position, text.to_string()))
    }

    fn retry(&mut self) -> Vec<Action> {
        let Some((position, text)) = self.last_question() else {
            self.info("There is no message to answer again.");
            return Vec::new();
        };
        let Some(model) = self.ready_model(true) else {
            return Vec::new();
        };
        self.chat.messages.truncate(position);
        self.send(model, text)
    }

    fn send(&mut self, model: Model, text: String) -> Vec<Action> {
        if self.chat.messages.is_empty() && self.chat.title == NEW_CHAT_TITLE {
            self.chat.title = title_from(&text);
        }
        let time = now();
        self.chat.updated_at = time;
        self.chat.messages.push(json!({
            "id": format!("m{time}"),
            "role": "user",
            "content": text,
            "createdAt": time,
        }));
        let messages: Vec<Value> = self
            .chat
            .messages
            .iter()
            .filter(|m| !m["content"].as_str().unwrap_or("").trim().is_empty())
            .map(|m| {
                let role = if m["role"] == "assistant" {
                    "assistant"
                } else {
                    "user"
                };
                json!({ "role": role, "content": m["content"] })
            })
            .collect();
        self.chat.messages.push(json!({
            "id": format!("m{}", time + 1),
            "role": "assistant",
            "content": "",
            "createdAt": time,
            "streaming": true,
            "source": {
                "model": model.name,
                "location": if model.cloud { "cloud" } else { "local" },
                "provider": model.provider_label,
            },
        }));
        self.last_reply += 1;
        self.streaming = Some(self.last_reply);
        self.scroll = 0;
        let mut actions = self.save();
        actions.push(Action::Send {
            number: self.last_reply,
            model: model.id,
            messages: messages.into(),
            use_memory: !self.private,
        });
        actions
    }

    fn run_command(&mut self, text: &str) -> Vec<Action> {
        let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let rest = clean_line(rest.trim());
        let changes_chat = matches!(
            name,
            "/new" | "/private" | "/chats" | "/search" | "/delete" | "/retry" | "/edit"
        );
        if changes_chat && self.is_streaming() {
            self.info("NOVA is still replying. Press Esc to stop it first.");
            return Vec::new();
        }
        self.input.clear();
        self.editing = None;
        match name {
            "/model" => {
                self.open_list(List::Models);
                if let Some(Overlay::Pick { filter, .. }) = &mut self.overlay {
                    *filter = rest;
                }
                return vec![Action::LoadModels];
            }
            "/chats" => {
                self.open_list(List::Chats);
                return vec![Action::LoadChats];
            }
            "/new" => self.new_chat(false),
            "/private" => self.new_chat(true),
            "/search" if rest.is_empty() => self.info("Type what to look for: /search words"),
            "/search" => return vec![Action::Search(rest)],
            "/retry" => return self.retry(),
            "/edit" => match self.last_question() {
                Some((position, text)) => {
                    self.editing = Some(position);
                    // A leading space keeps a slash from becoming a command.
                    let space = if text.starts_with('/') { " " } else { "" };
                    self.input.set(&format!("{space}{}", clean(&text)));
                }
                None => self.info("There is no message to change."),
            },
            "/copy" => {
                let answer = self.chat.messages.iter().rev().find_map(|m| {
                    let text = m["content"].as_str().filter(|t| !t.trim().is_empty())?;
                    (m["role"] == "assistant").then(|| clean(text))
                });
                match answer {
                    Some(text) => return vec![Action::Copy(text)],
                    None => self.info("There is no answer to copy."),
                }
            }
            "/export" if self.chat.messages.is_empty() => self.info("This chat is empty."),
            "/export" => {
                let name = export::file_name(&rest, &self.chat.title);
                return vec![Action::Export(name, export::markdown(&self.chat))];
            }
            "/remember" if rest.is_empty() => {
                self.info("Type what to remember: /remember I like tea")
            }
            "/remember" => return vec![Action::Remember(rest)],
            "/memories" => {
                self.open_list(List::Memories);
                return vec![Action::LoadMemories];
            }
            "/review" => return vec![Action::LoadSuggestions],
            "/rename" if rest.is_empty() => self.info("Type the new name: /rename New name"),
            "/rename" => {
                self.chat.title = rest.chars().take(MAX_TITLE).collect();
                return self.save();
            }
            "/delete" if self.chat.messages.is_empty() => self.info("This chat is empty."),
            "/delete" => self.overlay = Some(Overlay::ConfirmDelete),
            "/help" => self.overlay = Some(Overlay::Help),
            "/quit" | "/exit" => return self.quit(),
            _ => {
                self.input.set(text);
                self.error(format!(
                    "There is no {} command. To send this as a message, start it with a space.",
                    clean_line(name)
                ));
            }
        }
        Vec::new()
    }
}

fn chat_row(chat: &ChatSummary) -> (String, String, String) {
    (
        chat.id.clone(),
        clean_line(&chat.title),
        age(now() - chat.updated_at),
    )
}

fn age(milliseconds: i64) -> String {
    let minutes = milliseconds.max(0) / 60_000;
    match minutes {
        0 => "just now".to_string(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        1440..=2879 => "yesterday".to_string(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use nova_models::TokenUsage;

    pub fn model(id: &str, provider: &str) -> Model {
        let cloud = provider != "ollama";
        Model {
            id: id.into(),
            name: id
                .strip_prefix(&format!("{provider}/"))
                .unwrap_or(id)
                .into(),
            provider: provider.into(),
            provider_label: if cloud { "OpenRouter" } else { "Ollama" }.into(),
            cloud,
            context_length: cloud.then_some(1000),
        }
    }

    pub fn ready() -> App {
        let mut app = App::new(None);
        app.on_models(Ok(vec![
            model("qwen3.5", "ollama"),
            model("openrouter/z-ai/glm", "openrouter"),
        ]));
        app
    }

    fn press(app: &mut App, code: KeyCode) -> Vec<Action> {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    pub fn say(app: &mut App, text: &str) -> Vec<Action> {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
        press(app, KeyCode::Enter)
    }

    fn ctrl_c(app: &mut App) -> Vec<Action> {
        app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
    }

    #[test]
    fn a_message_is_saved_sent_and_counted() {
        let mut app = ready();
        let actions = say(&mut app, "Hello there");
        assert!(matches!(&actions[0], Action::Save(_, chat)
            if chat.title == "Hello there" && chat.messages[1]["streaming"] == false));
        assert_eq!(
            actions[1],
            Action::Send {
                number: 1,
                model: "qwen3.5".into(),
                messages: json!([{ "role": "user", "content": "Hello there" }]),
                use_memory: true,
            }
        );
        app.on_reply(1, Reply::Text("Hi".into()));
        app.on_reply(1, Reply::Text("!".into()));
        let usage = TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
            context_length: Some(4096),
        };
        let actions = app.on_reply(1, Reply::Done(Some(usage)));
        assert!(
            matches!(&actions[0], Action::Save(_, chat) if chat.messages[1]["content"] == "Hi!")
        );
        assert_eq!((app.used, app.context), (15, Some((15, Some(4096)))));
        // The stream closing afterwards changes nothing.
        assert!(app.on_reply(1, Reply::End).is_empty());
        app.on_reply(1, Reply::MemoriesPending(1));
        assert!(app
            .notice
            .as_ref()
            .unwrap()
            .1
            .contains("1 suggested memory"));

        // The next message carries the history.
        let actions = say(&mut app, "More");
        assert!(
            matches!(&actions[1], Action::Send { number: 2, messages, .. } if messages.as_array().unwrap().len() == 3)
        );
        assert_eq!(app.chat.title, "Hello there");
    }

    #[test]
    fn cloud_models_ask_once_per_chat_and_enter_is_not_a_yes() {
        let mut app = ready();
        app.pick(List::Models, "openrouter/z-ai/glm".into());
        assert!(say(&mut app, "hi").is_empty());
        assert_eq!(app.overlay, Some(Overlay::ConfirmCloud { retry: false }));
        assert!(press(&mut app, KeyCode::Enter).is_empty());
        assert_eq!(app.overlay, Some(Overlay::ConfirmCloud { retry: false }));
        assert!(press(&mut app, KeyCode::Char('n')).is_empty());
        assert_eq!(app.input.text(), "hi", "the message is kept");

        press(&mut app, KeyCode::Enter);
        let actions = press(&mut app, KeyCode::Char('y'));
        assert!(
            matches!(&actions[1], Action::Send { model, .. } if model == "openrouter/z-ai/glm")
        );
        app.on_reply(1, Reply::Text("ok".into()));
        app.on_reply(
            1,
            Reply::Done(Some(TokenUsage {
                input_tokens: 9,
                output_tokens: 1,
                context_length: None,
            })),
        );
        assert_eq!(
            app.context,
            Some((10, Some(1000))),
            "limit from the model list"
        );
        assert_eq!(say(&mut app, "again").len(), 2);
    }

    #[test]
    fn never_falls_back_to_a_cloud_model() {
        let mut app = App::new(Some("gone".into()));
        app.on_models(Ok(vec![model("openrouter/z-ai/glm", "openrouter")]));
        assert!(app.model().is_none());
        assert!(say(&mut app, "hi").is_empty());
        assert!(app.notice.is_some());
        let mut app = App::new(Some("openrouter/z-ai/glm".into()));
        app.on_models(Ok(vec![
            model("a", "ollama"),
            model("openrouter/z-ai/glm", "openrouter"),
        ]));
        assert!(app.model().unwrap().cloud, "a model the user picked stays");
    }

    #[test]
    fn stopping_keeps_what_arrived_and_ignores_the_rest() {
        let mut app = ready();
        say(&mut app, "hi");
        app.on_reply(1, Reply::Text("Par".into()));
        let actions = press(&mut app, KeyCode::Esc);
        assert_eq!(actions[0], Action::Cancel);
        assert!(matches!(&actions[1], Action::Save(_, chat)
            if chat.messages[1]["content"] == "Par" && chat.messages[1]["notices"][0] == "Stopped."));
        app.on_reply(1, Reply::Text("tial".into()));
        assert_eq!(app.last_content(), "Par");
    }

    #[test]
    fn errors_are_shown_but_not_sent_back_to_the_model() {
        let mut app = ready();
        say(&mut app, "hi");
        app.on_reply(1, Reply::Error("model not found".into()));
        assert!(!app.is_streaming());
        let actions = say(&mut app, "again");
        assert!(!sent(&actions).to_string().contains("not found"));
    }

    #[test]
    fn ctrl_c_stops_then_clears_then_quits() {
        let mut app = ready();
        say(&mut app, "hi");
        assert_eq!(ctrl_c(&mut app)[0], Action::Cancel);
        press(&mut app, KeyCode::Char('x'));
        assert!(ctrl_c(&mut app).is_empty());
        assert!(app.input.is_empty());
        assert_eq!(ctrl_c(&mut app), [Action::Quit]);
    }

    #[test]
    fn commands_complete_and_unknown_ones_are_kept() {
        let mut app = ready();
        press(&mut app, KeyCode::Char('/'));
        assert_eq!(app.matching_commands().len(), COMMANDS.len());
        press(&mut app, KeyCode::Char('c'));
        assert_eq!(press(&mut app, KeyCode::Enter), [Action::LoadChats]);
        press(&mut app, KeyCode::Esc);
        assert!(say(&mut app, "/etc/hosts is odd").is_empty());
        assert_eq!(app.input.text(), "/etc/hosts is odd");
        app.input.clear();
        assert_eq!(say(&mut app, " /etc/hosts is odd").len(), 2);
    }

    #[test]
    fn lists_filter_by_every_word() {
        let mut app = ready();
        say(&mut app, "/model");
        for c in "openr glm".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            [Action::RememberModel("openrouter/z-ai/glm".into())]
        );
        assert!(app.overlay.is_none());
        say(&mut app, "/model nothing-like-it");
        assert!(press(&mut app, KeyCode::Down).is_empty());
        assert!(press(&mut app, KeyCode::Enter).is_empty());
    }

    #[test]
    fn deleting_asks_and_starts_a_new_chat() {
        let mut app = ready();
        say(&mut app, "hi");
        assert!(say(&mut app, "/delete").is_empty());
        assert!(app.overlay.is_none(), "not while replying");
        app.input.clear();
        app.on_reply(1, Reply::Done(None));
        let id = app.id.clone();
        say(&mut app, "/delete");
        assert_eq!(press(&mut app, KeyCode::Char('y')), [Action::Delete(id)]);
        assert!(app.chat.messages.is_empty());
    }

    #[test]
    fn nothing_is_saved_while_saving_is_off() {
        let mut app = ready();
        app.on_chats(Ok((false, Vec::new())));
        assert_eq!(say(&mut app, "hi").len(), 1);
        assert!(app.on_reply(1, Reply::Done(None)).is_empty());
    }

    fn answered(app: &mut App, question: &str, answer: &str) {
        say(app, question);
        let number = app.last_reply;
        app.on_reply(number, Reply::Text(answer.into()));
        app.on_reply(number, Reply::Done(None));
    }

    fn sent(actions: &[Action]) -> &Value {
        actions
            .iter()
            .find_map(|a| match a {
                Action::Send { messages, .. } => Some(messages),
                _ => None,
            })
            .expect("a message was sent")
    }

    #[test]
    fn retry_replaces_the_last_answer() {
        let mut app = ready();
        assert!(say(&mut app, "/retry").is_empty());
        answered(&mut app, "one", "first");
        answered(&mut app, "two", "bad");
        let actions = say(&mut app, "/retry");
        assert_eq!(
            sent(&actions),
            &json!([
                { "role": "user", "content": "one" },
                { "role": "assistant", "content": "first" },
                { "role": "user", "content": "two" },
            ])
        );
        assert_eq!(app.chat.messages.len(), 4);
    }

    #[test]
    fn retry_with_a_cloud_model_asks_and_keeps_the_answer_until_yes() {
        let mut app = ready();
        answered(&mut app, "one", "first");
        app.pick(List::Models, "openrouter/z-ai/glm".into());
        press(&mut app, KeyCode::Char('x'));
        app.input.clear();
        assert!(say(&mut app, "/retry").is_empty());
        assert_eq!(app.overlay, Some(Overlay::ConfirmCloud { retry: true }));
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.last_content(), "first");
        say(&mut app, "/retry");
        sent(&press(&mut app, KeyCode::Char('y')));
        assert_eq!(app.chat.messages.len(), 2);
    }

    #[test]
    fn edit_replaces_the_last_message_only_when_sent() {
        let mut app = ready();
        answered(&mut app, " /etc is what", "a folder");
        say(&mut app, "/edit");
        assert_eq!(app.input.text(), " /etc is what");
        press(&mut app, KeyCode::Esc);
        assert!(app.input.is_empty() && app.editing.is_none());
        assert_eq!(app.chat.messages.len(), 2);
        say(&mut app, "/edit");
        let actions = say(&mut app, "?");
        assert_eq!(
            sent(&actions),
            &json!([{ "role": "user", "content": "/etc is what?" }])
        );
        // Another command drops the edit, so later messages are added as usual.
        app.on_reply(app.last_reply, Reply::Done(None));
        say(&mut app, "/edit");
        app.input.clear();
        say(&mut app, "/help");
        assert!(app.editing.is_none());
    }

    #[test]
    fn private_chats_are_not_saved_and_skip_memory() {
        let mut app = ready();
        say(&mut app, "/private");
        let actions = say(&mut app, "secret");
        assert!(matches!(
            &actions[..],
            [Action::Send {
                use_memory: false,
                ..
            }]
        ));
        assert!(app.on_reply(1, Reply::Done(None)).is_empty());
        assert!(say(&mut app, "/rename Hidden").is_empty());
        say(&mut app, "/new");
        assert!(!app.private);
        assert!(matches!(&say(&mut app, "hi")[0], Action::Save(..)));
    }

    #[test]
    fn copy_and_export_use_what_is_there() {
        let mut app = ready();
        assert!(say(&mut app, "/copy").is_empty());
        assert!(say(&mut app, "/export").is_empty());
        answered(&mut app, "hi", "an\x1b[0m answer");
        assert_eq!(
            say(&mut app, "/copy"),
            [Action::Copy("an[0m answer".into())]
        );
        assert!(matches!(&say(&mut app, "/export")[..],
            [Action::Export(name, text)] if name == "hi.md" && text.contains("an[0m answer")));
    }

    #[test]
    fn commands_that_need_text_wait_for_it() {
        let mut app = ready();
        assert!(say(&mut app, "/sea").is_empty());
        assert_eq!(app.input.text(), "/search ");
        assert!(press(&mut app, KeyCode::Enter).is_empty());
        app.input.clear();
        assert_eq!(
            say(&mut app, "/search big sea"),
            [Action::Search("big sea".into())]
        );
        app.on_found("big sea", Ok(Vec::new()));
        assert!(app.overlay.is_none());
        let chat = ChatSummary {
            id: "c1".into(),
            title: "Sea".into(),
            updated_at: 0,
        };
        app.on_found("big sea", Ok(vec![chat]));
        assert_eq!(press(&mut app, KeyCode::Enter), [Action::Open("c1".into())]);
        assert_eq!(
            say(&mut app, "/remember I like tea"),
            [Action::Remember("I like tea".into())]
        );
    }

    #[test]
    fn memories_are_deleted_and_reviewed_one_at_a_time() {
        let memory = |id: &str| Memory {
            id: id.into(),
            content: format!("memory {id}"),
            category: "notes".into(),
        };
        let mut app = ready();
        assert_eq!(say(&mut app, "/memories"), [Action::LoadMemories]);
        app.on_memories(Ok(vec![memory("a"), memory("b")]));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.overlay, Some(Overlay::Memory("b".into())));
        assert!(press(&mut app, KeyCode::Enter).is_empty());
        assert_eq!(
            press(&mut app, KeyCode::Char('d')),
            [Action::Forget("b".into())]
        );

        assert_eq!(say(&mut app, "/review"), [Action::LoadSuggestions]);
        app.on_suggestions(Ok(vec![memory("x"), memory("y")]));
        assert!(press(&mut app, KeyCode::Enter).is_empty());
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            [Action::Review("x".into(), true)]
        );
        assert_eq!(
            press(&mut app, KeyCode::Char('n')),
            [Action::Review("y".into(), false)]
        );
        assert!(app.overlay.is_none());
    }

    #[test]
    fn pasted_escape_codes_are_dropped() {
        let mut app = ready();
        app.on_paste("a\x1b[31m\r\nb");
        assert_eq!(app.input.text(), "a[31m\nb");
    }
}
