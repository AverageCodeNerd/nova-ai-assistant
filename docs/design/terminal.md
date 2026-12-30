# Design: NOVA in the terminal

Status: step 1 is released in 0.6.0.

`nova-cli` is a full-screen terminal app for chatting with NOVA. It shares the
desktop app's settings, models, memories and saved chats.

## Steps

1. **Chat (this step).** Streaming replies, model switching, saved chats, and a
   status line with model, token usage and context.
2. **Files, and running next to the desktop app.** Chat with files with an
   allow/decline prompt per change, and a private local connection to a NOVA
   that is already running.
3. **One-off questions.** `nova-cli "explain this error"`, with piped input.

## Decisions

- **Name.** The command is `nova-cli`. `scripts/install-linux-user.sh` already
  installs the desktop app as `~/.local/bin/nova`.
- **Same engine, same rules.** It starts the engine in its own process and
  calls the same in-process API router as the desktop app, so privacy consent,
  provider checks and secret detection cannot be bypassed. It opens no network
  port. While it runs, NOVA's schedules and monitors run too, as they do with
  the desktop app.
- **One NOVA at a time.** The engine locks its data folders. If the desktop app
  is open, `nova-cli` says so and exits. It never takes over the lock.
- **Config.** It uses the desktop app's `nova-agent.toml` in its data folder
  when there is one. `--config` and `NOVA_AGENT_CONFIG` still win, and a file
  named that way must exist.
- **Saved chats** use the desktop format. Messages are kept as raw JSON, so
  fields the terminal doesn't know (file steps, memory references) survive when
  a desktop chat is continued here.
- **Cloud models.** The first message to a provider in a chat asks first, as in
  the desktop app. The status line shows where messages go.
- **Privacy choices** are made in the desktop app. Until then memory and cloud
  models are off, and `nova-cli` says so.
- **Private chats** (`/private`) are never sent to the saved-chat store, and ask
  the engine with `enable_memory: false`.
- **Memories typed by the user** (`/remember`) are saved even when automatic
  memory is off, as in the engine's own rules. Its secret detection applies.
- **Clipboard.** `/copy` uses the OSC 52 terminal sequence, which also works over
  SSH. Terminals can refuse it and don't report back.
- **Untrusted text.** Model output, titles and pasted text are stripped of
  control characters, so a reply can't send escape codes to the terminal.
- **Logs** are not shown, because they would draw over the screen.

## Usage and context

`StreamChunk` has an optional `usage` on the last chunk of a reply:

| Provider | Tokens | Context size |
|---|---|---|
| Ollama | `prompt_eval_count`, `eval_count` | The size the model is loaded with, from `/api/ps` |
| OpenAI | `usage`, asked for with `stream_options` | Not reported |
| OpenRouter | same as OpenAI | `context_length` in its model list |
| Anthropic | `message_start` and `message_delta` | Not reported |
| Compatible services | `usage` if they send it. NOVA doesn't ask, because some reject the option | Not reported |

**Usage** is the tokens sent and received since the app was opened. A reply that
is stopped is not counted, because providers report the numbers at the end. **Context**
is the size of the last request and reply. Without a known limit only the
number is shown. NOVA doesn't guess a limit or calculate a price.

## Downloads

`nova-cli` is its own download, one archive for Linux and one for Windows, and
not part of the desktop installers. It works without the desktop app, needs no
graphics libraries, and adding it to the `.deb`, `.rpm` and AppImage would only
cover some systems. It has no updater, so it never contacts GitHub.

## Dependencies

`ratatui` and `crossterm`, only in the `nova-cli` crate. The desktop app and the
engine don't use them.
