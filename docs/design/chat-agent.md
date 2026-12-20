# Chat agent: file access from chat

Status: implemented, not yet released (planned for 0.3.0).

NOVA can read, search, create, edit, move and delete files from a normal chat,
in folders the user has chosen. The model works step by step inside a single
reply. For example, it can list a folder, read a file, edit it and read it
again to check the result. Every change to a file waits for the user to approve
it in the chat.

## Goals and limits

- NOVA only reaches folders the user picked in **Settings → Files**. The list
  starts empty.
- Reading needs no approval. Creating, editing, moving and deleting always
  need approval in chat, whatever the Tasks permissions page says. A denial on
  that page still applies.
- Delete moves the file to the system trash, so it can be restored.
- No shell commands from chat. `command.execute` stays in Tasks only.
- File access is off by default, and the user turns it on per message with the
  **Files** button in the chat box.
- It works with any model that supports tool calling: Claude, OpenAI models,
  OpenAI-compatible servers, and Ollama models with tool support (for example
  Llama 3.1+, Qwen 2.5+ and Mistral). Small local models can be unreliable at it.

## Reused pieces

The file tools, path rules and permission rules already existed in
`nova-tasks` for the Tasks page. The chat agent calls the same code, so both
features share one set of safety rules:

- `ToolRegistry` runs the `fs.*` handlers with schema validation and timeouts.
- `paths::authorize_path` requires absolute paths, rejects `..`, resolves
  symlinks and checks that the result is inside a trusted folder.
- `PermissionManager::check` decides Allow / RequireApproval / Deny from the
  per-permission defaults and the user's overrides.

## Model providers (`nova-models`)

New types in `types.rs`:

- `ToolSpec { name, description, parameters }`, where `parameters` is a JSON
  Schema.
- `ToolCall { id, name, arguments }`.
- `AgentMessage { role, content, tool_calls, tool_call_id }`, where `role` is
  System, User, Assistant or Tool.
- `ToolChatRequest { model, messages, tools }` and
  `ToolChatResponse { content, tool_calls }`.

`ModelProvider` gets one new method, `chat_with_tools`. The default returns
`InvalidRequest("this provider does not support tool calling")`, so other
implementations, such as test mocks, keep compiling. It does not stream.

| Provider | Endpoint | Tool calls out | Tool results in |
|---|---|---|---|
| Ollama | `POST /api/chat`, `stream: false`, `tools` | `message.tool_calls[].function` (arguments are an object; ids are generated) | `{"role":"tool","content":…}` |
| OpenAI and compatible | `POST /chat/completions`, `tools` | `choices[0].message.tool_calls[]` (arguments are a JSON string) | `{"role":"tool","tool_call_id":…}` |
| Anthropic | `POST /v1/messages`, `tools` | `tool_use` content blocks | a user message with `tool_result` blocks |

Tool names exposed to models use only letters and underscores, because OpenAI
and Anthropic reject dots. For example, `read_file` maps to `fs.read_file`.

## Agent loop (`nova-agent/src/api/chat_agent.rs`)

`POST /v1/chat/files` takes the same body as `POST /v1/chat` and runs the
agent loop instead of the plain stream. Everything else stays the same: auth,
cloud consent, memory context, cancel and the final `memory_proposals`. It
returns `400` when no folder is shared.

File access is a separate route rather than a body field because
`nova-server` grants client permissions by path. `/v1/chat/files` needs the
`execute` permission, the same as running a task, and `/v1/chat/approve`
needs `approvals`. A client with only `chat` cannot reach files.

1. The engine adds a system message with the trusted folders and the rules:
   use absolute paths, read before editing, and keep edits small.
2. It calls `chat_with_tools` with the eight file tools.
3. For each tool call, it maps the name, then runs `PermissionManager::check`.
   - **Deny:** it sends the error back to the model.
   - **Allow:** it runs the tool through `ToolRegistry`.
   - **RequireApproval:** it emits `approval_required` and waits. If the user
     rejects, or does not answer within 10 minutes, the model is told the user
     declined.
4. Each tool result goes back to the model, capped at 32 KB of text.
5. When the model answers without tool calls, the text is sent as a `chunk`
   with `done: true`.
6. The loop stops after 25 model calls with a clear message.

Only the final assistant text is kept in the conversation history. The tool
steps are shown in the chat but are not resent on later turns.

### SSE events

| Event | Fields |
|---|---|
| `tool_call` | `id`, `tool`, `input`, `summary` (for example "Read notes.txt") |
| `tool_result` | `id`, `ok`, `summary`, `error?` |
| `approval_required` | `approval_id`, `tool`, `input`, `paths`, `reason`, `reversible` |
| `approval_resolved` | `approval_id`, `approved` |

### Approvals

`POST /v1/chat/approve` with `{ "approval_id": "…", "approve": true }`.
Pending approvals are held in memory in `AppState.chat_approvals` as one-shot
channels. Ids are random UUIDs and only work once. Cancelling the chat drops
them, which counts as a rejection. Nothing about chat approvals is stored on
disk.

## Settings → Files

This screen lists the trusted folders, lets the user add one by path, and
removes them. It uses the existing `/v1/tasks/permissions` and
`/v1/tasks/permissions/trusted` endpoints. The engine refuses to trust:

- the filesystem root, such as `/` or `C:\`
- the home folder itself
- system folders such as `/etc`, `/usr`, `/bin`, `/boot`, `/proc`, `/sys`,
  `/dev`, `/var`, `C:\Windows` and `C:\Program Files`

This applies to Tasks too.

## Trash

`fs.delete_file` now calls the `trash` crate, which uses the freedesktop trash
on Linux, the Recycle Bin on Windows and the Trash on macOS. This is a new
dependency. It is small, widely used, and the only portable way to reach the
system trash. Writing the trash code ourselves would mean the freedesktop spec
plus Win32 shell calls.

## Privacy

With a cloud model, the file contents NOVA reads are sent to that provider as
part of the chat. This is covered by the existing **Cloud AI providers**
consent. The chat shows a note the first time file access is used with a cloud
model.
