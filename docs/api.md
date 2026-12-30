# NOVA Phase 7 — developer API

Version: `v1`. The server publishes a machine-readable overview at `GET /v1/developers/manifest`.

## Transport

| Runtime | Transport | Authentication |
|---|---|---|
| Standalone desktop | Tauri in-process dispatch through the same axum router (`nova_request`, `nova_stream`, `nova_events`) | Internal process secret; no token exposed to the frontend |
| Headless server | HTTP/HTTPS on the configured bind | `Authorization: Bearer <client-token>` |
| Dashboard events | WebSocket `/v1/events` | Subprotocol `nova-auth.<hex-token>` |
| Desktop events | Tauri channel via `nova_events` | Internal process secret |

Tokens are **never** accepted in query strings or JSON bodies. The server rejects requests containing a `token` query parameter or body field. Credentials are never logged.

Typed requests/responses use JSON. Errors are HTTP status codes with a JSON `{"error":"..."}` body where the engine supplies one; security rejections include a plain reason string. New transport failures use:

- `400` invalid Host header, token in URL/body, malformed payload;
- `401` missing/invalid/revoked/expired credential;
- `403` missing client permission, unaccepted Origin, disabled service control;
- `413` body above `security.request_body_limit_bytes`;
- `429` authentication lockout, with `Retry-After`;
- `503` engine not ready.

## Client permissions

Create credentials with `nova-server.exe clients add --name ... --permissions ...` or the authorized `POST /v1/clients` endpoint. Available permissions:

| Permission | Grants |
|---|---|
| `status` | Lifecycle status and event stream |
| `models` | Model discovery/status (local; cloud models only with consent and `?scope=all`) |
| `chat` | Streaming chat |
| `memory_read` / `memory_write` | Memory reads / writes, approvals, backup, restore |
| `tasks` | Read tasks |
| `execute` | Create/start/pause/cancel tasks |
| `approvals` | Approve or reject task actions |
| `config` | Automation, scheduler, monitors, privacy, improvement, intelligence settings |
| `clients` | Client credential management |
| `dashboard` | Aggregate dashboard and manifest |
| `engine_control` | Explicitly exposed runtime operations only; service control is always rejected by the server transport |
| `providers` | Optional cloud provider settings and API keys (`/v1/providers/*`). Not implied by any other permission |

Permissions gate **transport access only**. They never widen task tool permissions, trusted directories, action approvals, privacy consent, or delegation limits. No endpoint grants unrestricted tool execution; task execution always goes through the existing planner, validator, permission manager, and approvals.

## Endpoint groups

All engine routes are reused unchanged from `nova-agent`:

| Group | Examples | Notes |
|---|---|---|
| Core | `GET /health`, `GET /v1/status`, `WS /v1/events` | Health is public; status/events require `status` |
| Automation | `/v1/automation/*` | Mode and capability state |
| Scheduler | `/v1/scheduler/*` | Schedules, runs, enable/disable, run-now |
| Monitors | `/v1/events/monitors/*` | Rules, triggers, scans |
| Notifications | `/v1/notifications/*` | Local notification center |
| Privacy | `/v1/privacy/*` | Setup, consent categories, withdrawal |
| Improvement | `/v1/improvement/*` | Bounded proposals only; protected targets rejected |
| Intelligence | `/v1/intelligence/*` | Decisions, routing, context, verification, delegation, feedback |
| Models | `/v1/models/*` | Local Ollama provider status and model list. `GET /v1/models?scope=all` adds cloud models (when the `cloud_models` consent is on) as `{...ModelInfo, provider, location:"local"\|"cloud"}`; without `scope=all` the response is unchanged |
| Model guide | `GET /v1/model-guide`, `GET`/`POST /v1/model-guide/downloads`, `POST /v1/model-guide/downloads/cancel` | This computer's hardware, the built-in model list, and downloads through Ollama. Start and cancel take `{"model":"gemma4:12b"}` and only accept listed models: `404` unlisted, `409` already downloading, `507` not enough disk space. In `nova-server` all of it needs `config`. See [design/model-guide.md](design/model-guide.md) |
| Chat | `POST /v1/chat`, `POST /v1/chat/cancel` | SSE stream of typed chunks/events. Accepts local names or prefixed cloud ids (see below) |
| Chat with files | `POST /v1/chat/files`, `POST /v1/chat/approve` | Chat that can read and change files in the shared folders (see below and [docs/design/chat-agent.md](design/chat-agent.md)). In `nova-server`, `/v1/chat/files` needs `execute` and `/v1/chat/approve` needs `approvals` |
| Saved chats | `GET`/`DELETE /v1/conversations`, `GET`/`PUT`/`DELETE /v1/conversations/:id`, `POST /v1/conversations/search`, `PUT /v1/conversations/settings` | The owner's chat history (see below). Not mapped in `nova-server`, so remote clients get `403` |
| Providers | `GET /v1/providers`, `PUT /v1/providers/:id`, `DELETE /v1/providers/:id`, `DELETE /v1/providers/:id/key`, `POST /v1/providers/:id/test` | Optional cloud providers (`anthropic`, `openai`, `openrouter`, `custom:<name>`). API keys are write-only: responses carry `key_set` and `key_hint` (`…a1b2`) only. `test` contacts the provider and requires the `cloud_models` consent |
| Memory | `/v1/memory/*` | CRUD, search, pending approvals, reindex, backup, restore, config |
| Tasks | `/v1/tasks/*` | Create, plan, start, pause, resume, cancel, approvals, permissions, tools, history, events |
| Startup | `GET /v1/startup/checks` | Desktop launch checklist: engine, data folders, Ollama, models, and a `cloud` row when a cloud provider is turned on (from saved settings; providers are not contacted). Returns `{overall, checks:[{id,label,status,detail,hint?}]}` with `status` `ok`/`warning`/`error`. Not mapped in `nova-server`, so remote clients get `403` (it reports local folder paths) |

Server-only additions:

| Route | Permission | Purpose |
|---|---|---|
| `GET /v1/runtime/health` | public | Liveness, lifecycle state, uptime, version |
| `GET /v1/runtime/ready` | public | Readiness probe |
| `GET /v1/runtime/dashboard` | `dashboard` | Permission-filtered aggregate view |
| `GET /v1/clients` | `clients` | List client metadata (never tokens) |
| `POST /v1/clients` | `clients` | Create client; token returned once |
| `PUT /v1/clients/:id/permissions` | `clients` | Update permissions |
| `POST /v1/clients/:id/rotate` | `clients` | Rotate token |
| `POST /v1/clients/:id/revoke` | `clients` | Revoke token |
| `DELETE /v1/clients/:id` | `clients` | Delete client record |
| `GET /v1/developers/manifest` | `dashboard` | Endpoint groups, permissions, event kinds |

## Task and chat example

```text
POST /v1/tasks
Authorization: Bearer <token>
Content-Type: application/json

{"objective":"Summarize the local project","model":"qwen2.5-coder:14b","start":true}
```

The planner validates the objective and plan before execution. Tool access is limited to the registered tool set and the task's trusted directories/permissions; approvals remain authoritative.

```text
POST /v1/chat
Authorization: Bearer <token>
Content-Type: application/json

{"model":"qwen2.5-coder:14b","messages":[{"role":"user","content":"Hello"}]}
```

Response is `text/event-stream` with `data:` frames containing `{type,content,done}` or typed event/error records. `chunk` frames also carry `model`, `provider`, and `location` (`local`/`cloud`). The last `chunk` (`done: true`) has `usage` when the provider reports it: `{"input_tokens":…,"output_tokens":…,"context_length":…}`; `context_length` is left out when unknown.

Model ids: plain names (`qwen2.5:7b`) are Ollama models. Cloud models are prefixed with their provider id: `anthropic/<model>`, `openai/<model>`, `openrouter/<maker>/<model>`, `custom:<name>/<model>`. A cloud id needs the `cloud_models` privacy consent (`403` otherwise) and an enabled provider (`503` otherwise); NOVA never falls back to another provider. Relevant memories are attached to cloud chats only with the separate `cloud_memory_context` consent; otherwise a `{"type":"cloud_notice","reason":"memories_withheld"}` frame is sent. Errors before the stream starts are JSON `{"error": "..."}` with `400`, `403`, `404`, `429` (provider rate limit), `502` (provider error, including a rejected API key), or `503`.

### Chat with files

`POST /v1/chat/files` takes the same body as `/v1/chat`. The model may then
call eight file tools (`list_directory`, `read_file`, `search_files`,
`get_file_info`, `create_file`, `edit_file`, `move_file`, `delete_file`) on
paths inside the trusted folders (`/v1/tasks/permissions`). It returns `400`
when no folder is shared. The stream adds these frames:

| `type` | Fields |
|---|---|
| `tool_call` | `id`, `tool`, `input`, `summary` |
| `approval_required` | `approval_id`, `id`, `tool`, `summary`, `input`, `paths`, `reason`, `reversible` |
| `approval_resolved` | `approval_id`, `approved` |
| `tool_result` | `id`, `ok`, `summary`, `error?` |

Reads run without approval. Creating, editing, moving and deleting (to the
system trash) wait for `POST /v1/chat/approve` with
`{"approval_id":"…","approve":true}`, which returns `204`, or `404` for an
unknown or already answered id. No answer within 10 minutes, or cancelling the
chat, counts as declined. A cloud model gets a `cloud_notice` frame with
`reason: "files_shared"` first, because the file contents it reads are sent to
that provider.

### Saved chats

| Request | Result |
|---|---|
| `GET /v1/conversations` | `{saving, conversations:[{id,title,updated_at}]}`, newest first |
| `GET /v1/conversations/:id` | `{title, updated_at, messages, cloud_confirmed}`, or `404` |
| `PUT /v1/conversations/:id` | Creates or replaces a chat with that same body: `204`, `400` for a bad id or a title over 200 characters, `409` while saving is off |
| `DELETE /v1/conversations/:id` | `204`, also when it is already gone |
| `DELETE /v1/conversations` | Deletes every chat: `{deleted}` |
| `POST /v1/conversations/search` | `{"query":"…"}` returns `{ids}` of chats whose title or messages contain the text, ignoring case |
| `PUT /v1/conversations/settings` | `{"saving":false}` stops saving. Chats already saved stay |

`/v1/chat` does not save anything itself; the app saves a chat after it
changes. `messages` is stored as the app sends it. The app leaves out the text
of memories used in a reply and marks unfinished file steps as stopped, so an
old approval cannot be answered later.

## Events

`AgentEvent` is `{kind,message,timestamp}`. Subsystem events from tasks, intelligence, delegation, automation, scheduler, monitors, privacy, improvement, notifications, and lifecycle are multiplexed onto the same stream. Structured payloads use JSON strings in `message` where the existing Phase 1–6 code does so.

## Limits and boundaries

- Inference is local by default. Cloud providers (Anthropic, OpenAI, OpenRouter, OpenAI-compatible) are opt-in: privacy consent, a configured provider, and an explicitly chosen cloud model are all required, and they are never a fallback. Tasks, delegation, the intelligence core, and memory embeddings always use the local provider. There is no automatic model download.
- Intelligence does not grant permissions; sub-agents are scoped and resource-limited.
- Learning proposals stay inside the existing approval/privacy flow and protected-target list.
- Frontend live updates reuse this event stream; there is no second event bus.
