//! NOVA in the terminal. See docs/design/terminal.md.

mod app;
mod client;
mod export;
mod input;
mod logo;
mod startup;
mod text;
mod theme;
mod ui;

use crossterm::clipboard::CopyToClipboard;
use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, Event, EventStream, KeyEventKind,
};
use crossterm::execute;
use futures_util::StreamExt;
use nova_platform::paths::{PathKind, PlatformPaths};
use std::io::{stdout, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use app::{Action, App};
use client::{ChatSummary, Client, Memory, Model, Reply, SavedChat};

/// Something the engine finished.
enum Update {
    Models(Result<Vec<Model>, String>),
    Chats(Result<(bool, Vec<ChatSummary>), String>),
    Opened(String, Result<SavedChat, String>),
    Saved(Result<(), String>),
    Deleted(Result<(), String>),
    Found(String, Result<Vec<ChatSummary>, String>),
    Memories(Result<Vec<Memory>, String>),
    Suggestions(Result<Vec<Memory>, String>),
    Done(Result<String, String>),
    Reply(u64, Reply),
    PrivacyNotChosen,
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("nova-cli: {}", text::clean(&error));
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let options = startup::parse(std::env::args().skip(1))
        .map_err(|error| format!("{error}\n\n{}", startup::HELP))?;
    if options.help {
        println!("{}", startup::HELP);
        return Ok(());
    }
    if options.version {
        println!("nova-cli {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if !std::io::stdin().is_terminal() || !stdout().is_terminal() {
        return Err("this needs a terminal; piped input is not supported yet".into());
    }

    let config_file = startup::config_file(&options)?;
    if let Some(folder) = config_file.parent().filter(|_| !config_file.exists()) {
        nova_platform::fs::ensure_private_dir(folder)
            .map_err(|error| format!("cannot prepare {}: {error}", folder.display()))?;
    }
    std::env::set_var("NOVA_AGENT_CONFIG", &config_file);
    let config = nova_agent::engine::load_config()?;
    let engine = nova_agent::engine::start(config).await.map_err(|error| {
        if startup::already_running(&error) {
            "NOVA is already running. Close the NOVA desktop app (or the other nova-cli) \
             first: only one can use your chats and memories at a time."
                .to_string()
        } else {
            error
        }
    })?;

    // Installs a panic hook that restores the terminal.
    let mut terminal = ratatui::init();
    let _ = execute!(stdout(), EnableBracketedPaste);
    let result = chat(&mut terminal, Client::new(engine.clone()), options.model).await;
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();

    engine.shutdown_now().await;
    engine.release_instance_locks().await;
    result
}

async fn chat(
    terminal: &mut ratatui::DefaultTerminal,
    client: Client,
    model: Option<String>,
) -> Result<(), String> {
    let (updates, mut incoming) = unbounded_channel();
    let (storage, storage_actions) = unbounded_channel();
    let storage_worker = tokio::spawn(store(client.clone(), storage_actions, updates.clone()));

    let mut app = App::new(model.or_else(remembered_model));
    load_models(&client, &updates);
    let _ = storage.send(Action::LoadChats);
    {
        let (client, updates) = (client.clone(), updates.clone());
        tokio::spawn(async move {
            if !client.privacy_chosen().await {
                let _ = updates.send(Update::PrivacyNotChosen);
            }
        });
    }

    let mut keys = EventStream::new();
    let mut reply: Option<tokio::task::JoinHandle<()>> = None;
    let mut stop = std::pin::pin!(stop_signal());
    let result = 'main: loop {
        if let Err(error) = terminal.draw(|frame| ui::draw(frame, &mut app)) {
            break Err(error.to_string());
        }
        let actions = tokio::select! {
            event = keys.next() => match event {
                Some(Ok(Event::Key(key))) if key.kind != KeyEventKind::Release => app.on_key(key),
                Some(Ok(Event::Paste(text))) => {
                    app.on_paste(&text);
                    Vec::new()
                }
                Some(Ok(_)) => Vec::new(),
                Some(Err(error)) => break Err(error.to_string()),
                None => app.quit(),
            },
            Some(update) = incoming.recv() => {
                let mut actions = apply(&mut app, update);
                // Take everything that is waiting, then draw once.
                while let Ok(update) = incoming.try_recv() {
                    actions.extend(apply(&mut app, update));
                }
                actions
            }
            () = &mut stop => app.quit(),
        };
        for action in actions {
            match action {
                Action::LoadModels => load_models(&client, &updates),
                Action::RememberModel(id) => remember_model(&id),
                Action::Copy(text) => {
                    let sent = execute!(stdout(), CopyToClipboard::to_clipboard_from(text));
                    app.on_done(match sent {
                        // The terminal does the copying and doesn't answer.
                        Ok(()) => Ok("Answer sent to the clipboard. If pasting doesn't work, \
                                      your terminal blocks this."
                            .into()),
                        Err(error) => Err(format!("Copying failed: {error}")),
                    });
                }
                Action::Export(name, text) => {
                    app.on_done(export::write(&name, &text).map(|path| {
                        let folder = path.parent().unwrap_or(&path).display().to_string();
                        let file = path.file_name().unwrap_or_default().to_string_lossy();
                        format!("Saved {file} in {folder}")
                    }))
                }
                Action::Send {
                    number,
                    model,
                    messages,
                    use_memory,
                } => {
                    let (client, updates) = (client.clone(), updates.clone());
                    reply = Some(tokio::spawn(async move {
                        client
                            .chat(&model, messages, use_memory, |part| {
                                let _ = updates.send(Update::Reply(number, part));
                            })
                            .await;
                    }));
                }
                Action::Cancel => {
                    // Finished before the next message can start, so it can
                    // never stop the wrong reply.
                    client.cancel().await;
                    if let Some(task) = reply.take() {
                        task.abort();
                    }
                }
                Action::Quit => break 'main Ok(()),
                stored => {
                    let _ = storage.send(stored);
                }
            }
        }
    };
    // Let the last save finish.
    drop(storage);
    let _ = storage_worker.await;
    result
}

fn apply(app: &mut App, update: Update) -> Vec<Action> {
    match update {
        Update::Models(result) => app.on_models(result),
        Update::Chats(result) => app.on_chats(result),
        Update::Opened(id, result) => app.on_opened(id, result),
        Update::Saved(result) => app.on_saved(result),
        Update::Deleted(result) => {
            if let Err(error) = result {
                app.error(format!("The chat could not be deleted: {error}"));
            }
        }
        Update::Found(query, result) => app.on_found(&query, result),
        Update::Memories(result) => app.on_memories(result),
        Update::Suggestions(result) => app.on_suggestions(result),
        Update::Done(result) => app.on_done(result),
        Update::Reply(number, part) => return app.on_reply(number, part),
        Update::PrivacyNotChosen => app
            .info("Automatic memory and cloud models are off until you choose in the desktop app."),
    }
    Vec::new()
}

fn load_models(client: &Client, updates: &UnboundedSender<Update>) {
    let (client, updates) = (client.clone(), updates.clone());
    tokio::spawn(async move {
        let _ = updates.send(Update::Models(client.models().await));
    });
}

/// Runs everything that touches saved chats and memories, one at a time and in order, so a
/// late save can't bring back a deleted chat.
async fn store(
    client: Client,
    mut actions: UnboundedReceiver<Action>,
    updates: UnboundedSender<Update>,
) {
    while let Some(action) = actions.recv().await {
        let update = match action {
            Action::LoadChats => Update::Chats(client.chats().await),
            Action::Save(id, chat) => Update::Saved(client.save(&id, &chat).await),
            Action::Delete(id) => Update::Deleted(client.delete(&id).await),
            Action::Open(id) => {
                let chat = client.open(&id).await;
                Update::Opened(id, chat)
            }
            Action::Search(query) => {
                let found = client.search(&query).await;
                Update::Found(query, found)
            }
            Action::LoadMemories => Update::Memories(client.memories().await),
            Action::Remember(text) => Update::Done(
                client
                    .remember(&text)
                    .await
                    .map(|()| "Memory saved.".into())
                    .map_err(|e| format!("The memory was not saved: {e}")),
            ),
            Action::Forget(id) => Update::Done(
                client
                    .forget(&id)
                    .await
                    .map(|()| "Memory deleted.".into())
                    .map_err(|e| format!("The memory could not be deleted: {e}")),
            ),
            Action::LoadSuggestions => Update::Suggestions(client.suggestions().await),
            Action::Review(id, keep) => {
                let done = if keep {
                    "Memory kept."
                } else {
                    "Suggestion dropped."
                };
                Update::Done(
                    client
                        .review(&id, keep)
                        .await
                        .map(|()| done.into())
                        .map_err(|e| format!("The suggestion could not be handled: {e}")),
                )
            }
            _ => continue,
        };
        let _ = updates.send(update);
    }
}

/// The terminal was closed, or the system asked NOVA to stop.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let (Ok(mut hangup), Ok(mut terminate)) = (
            signal(SignalKind::hangup()),
            signal(SignalKind::terminate()),
        ) {
            tokio::select! {
                _ = hangup.recv() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    std::future::pending::<()>().await
}

/// Where the last picked model is kept. The desktop app's files are not used,
/// so the two can't disturb each other's choice.
fn model_file() -> Option<PathBuf> {
    let folder = PlatformPaths::from_env()
        .app_dir_named(PathKind::State, "nova-cli")
        .ok()?;
    Some(folder.join("model"))
}

fn remembered_model() -> Option<String> {
    let id = std::fs::read_to_string(model_file()?).ok()?;
    Some(id.trim().to_string()).filter(|id| !id.is_empty())
}

/// Only a convenience, so failing to write it is not reported.
fn remember_model(id: &str) {
    if let Some(file) = model_file() {
        if let Some(folder) = file.parent() {
            let _ = nova_platform::fs::ensure_private_dir(folder);
        }
        let _ = nova_platform::fs::write_private_file(&file, id.as_bytes());
    }
}
