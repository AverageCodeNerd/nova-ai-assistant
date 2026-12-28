# Design: optional cloud model providers

Status: **approved.** All four phases are implemented: provider clients, engine wiring (registry, storage, consent, API, chat routing), the user interface, and the README/website/installation wording. Not yet verified against the real Anthropic or OpenAI services; tests use local fakes. Decisions in §13 were accepted as recommended: chat-only in v1, owner-only key file, the memory-sharing switch exists (off by default), no extra first-class providers.

## 1. Goal

Let users connect **Claude (Anthropic)**, **ChatGPT (OpenAI)**, **OpenRouter** (see §14), and **any OpenAI-compatible service** (Groq, Mistral, Together, LM Studio, …) alongside local Ollama models, without weakening NOVA's default privacy guarantees.

### Non-goals (v1)

- Signing in with a ChatGPT Plus / Claude Pro subscription. Neither vendor allows third-party apps to use those logins; connections use **API keys** billed by the provider.
- Sending tasks, the intelligence core, delegation, or memory embeddings to the cloud (see §6).
- Cost tracking, budgets, or token accounting.
- Downloading or managing cloud models. NOVA only lists what the provider offers.

## 2. Principles

1. **Local by default.** A fresh install behaves exactly as today. Ollama stays the default provider; nothing leaves the machine until the user turns a cloud provider on.
2. **Explicit, layered consent.** Turning on cloud models needs a privacy consent *and* a configured provider *and* a deliberate model choice.
3. **Always visible.** Any message that will go to a cloud provider is clearly marked as such before it is sent.
4. **Secrets never travel back.** API keys are written once, stored owner-only, and never returned by any API, log, or event.
5. **Small, isolated changes.** Reuse the existing `ModelProvider` trait, outbound TLS policy, private-file helpers, privacy categories, and permission map. No new crates beyond what the workspace already uses.

## 3. How it works today

| Piece | Today |
|---|---|
| `nova-models/src/provider.rs` | `ModelProvider` trait: `status`, `list_models`, `show_model`, `chat`, `chat_stream`. |
| `nova-models/src/ollama.rs` | The only implementation. Uses `nova_platform::outbound` (rustls; remote URLs must be HTTPS). |
| `nova-models/src/registry.rs` | `ModelRegistry` holds **one** provider (`new_ollama`). |
| `nova-agent/src/api/chat.rs` | `/v1/chat` calls `registry.provider().chat_stream(...)`, optionally injecting retrieved memories as a system message. |
| `nova-agent/src/engine.rs` | Tasks and the intelligence core receive `registry.shared_provider()` (Ollama). |
| `nova-memory/src/embeddings.rs` | Embeddings call Ollama directly. |
| `nova-privacy` | Consent categories; external ones start off. |
| `nova-server/src/permissions.rs` | Maps every route prefix to a permission; unmapped routes are denied. |
| `src/pages/Chat/ChatPage.tsx` | Model picker already takes `{ id, name, provider }` and hard-codes `provider: "Ollama"`. |

The trait was written with "future engines" in mind, so the change is mostly additive.

## 4. Provider kinds

| Kind | Endpoint | Auth | Streaming format |
|---|---|---|---|
| `anthropic` | `https://api.anthropic.com/v1/messages` (fixed) | `x-api-key` + `anthropic-version` header | SSE: `content_block_delta` events with `delta.text`; `message_stop` ends. |
| `openai` | `https://api.openai.com/v1/chat/completions` (fixed) | `Authorization: Bearer` | SSE: `data: {choices[0].delta.content}`; `data: [DONE]` ends. |
| `openrouter` | `https://openrouter.ai/api/v1/chat/completions` (fixed) | `Authorization: Bearer` | Same as `openai`. |
| `openai_compatible` | User-supplied base URL | `Authorization: Bearer` (key optional for loopback servers like LM Studio) | Same as `openai`. |

Model discovery uses each provider's `GET /v1/models`. Details that matter:

- **Anthropic system prompt.** It must be sent as the top-level `system` field, not as a message, so NOVA merges all `System` messages (including the memory-context message) into that field.
- **Anthropic `max_tokens`.** This is required. The default is 4096, configurable per provider.
- **Custom base URLs** go through `validate_api_base_url` (new in `nova-platform::outbound`, next to the Ollama check `validate_provider_base_url`, which is unchanged). It has the same rules — HTTPS for remote hosts, plain HTTP only for loopback, no embedded credentials, queries, or fragments — but keeps a path, because OpenAI-compatible services live under one (`https://openrouter.ai/api/v1`). A remote OpenAI-compatible service also requires a key. Redirects stay same-origin (existing policy).
- **Number of custom services.** Several `openai_compatible` entries are allowed, each with its own id and label.

### New code

```
nova-models/src/
  anthropic.rs        AnthropicProvider: ModelProvider
  openai.rs           OpenAiProvider: ModelProvider (used for openai + openai_compatible)
  sse.rs              small shared SSE decoder (both providers stream SSE)
  cloud.rs            ApiKey (redacted Debug/Display), HTTP error mapping, stream driver
nova-models/tests/
  cloud_providers.rs  end-to-end tests against a loopback fake provider
```

Cancelling a reply (dropping the stream) closes the provider connection immediately, even while the provider is only sending keep-alives.

`ProviderError` gains two variants so the UI can give useful messages:

- `Auth(String)` for 401/403, shown as "API key was rejected".
- `RateLimited(Option<u64>)` for 429, carrying the retry-after value in seconds.

## 5. Model identity and the registry

### Model ids

Plain names stay Ollama, so existing conversations, `tasks.default_model`, routing preferences, and saved settings keep working unchanged. Cloud models get a provider prefix:

```
qwen2.5:7b                       → Ollama (unchanged)
anthropic/claude-sonnet-5-5      → provider "anthropic", upstream model "claude-sonnet-5-5"
openai/gpt-5                     → provider "openai"
openrouter/openai/gpt-5          → provider "openrouter", upstream "openai/gpt-5"
custom:lm-studio/qwen/…          → provider "custom:lm-studio", upstream "qwen/…"
```

The prefix is split on the **first** `/` only, because upstream ids may contain `/`. Ollama tags never start with a known provider prefix, and a plain name with no prefix always resolves to Ollama.

### Registry

`ModelRegistry` becomes a small router:

```rust
pub struct ModelRegistry {
    local: Arc<dyn ModelProvider>,                       // Ollama, always present
    cloud: RwLock<BTreeMap<String, Arc<dyn ModelProvider>>>, // enabled, consented providers only
}

impl ModelRegistry {
    pub fn resolve(&self, model_id: &str) -> Result<(Arc<dyn ModelProvider>, String), ProviderError>;
    pub async fn list_all_models(&self) -> Vec<ModelInfo>;  // local + each cloud provider, failures reported per provider
    pub fn shared_provider(&self) -> Arc<dyn ModelProvider>; // unchanged: still the LOCAL provider
}
```

- `shared_provider()` keeps returning Ollama, so **tasks and the intelligence core are untouched** in v1.
- `resolve` refuses any cloud id when the provider is disabled or consent is withdrawn. It returns `ProviderError::Unavailable("cloud models are turned off")` and **never falls back** to another provider silently.
- Listed models carry `provider` and `location: "local" | "cloud"`. As built, this is a `ListedModel` wrapper that flattens `ModelInfo` on the wire, so `ModelInfo` itself and its many constructors are unchanged.

## 6. What may go to the cloud (v1)

| Data | Sent to a cloud model? |
|---|---|
| The chat messages in a conversation that uses a cloud model | **Yes.** This is the point of the feature, and the UI says so. |
| Retrieved long-term memories (memory context) | **No**, unless the user also enables **"Share memories with cloud models"** (separate consent, off by default). |
| Project files, task plans, tool output | **No.** Tasks, delegation, and the intelligence core stay on the local provider in v1. |
| Embeddings / memory search | **No.** Always Ollama. |
| Memory extraction after a reply | Runs locally, as today. A cloud reply can become a local memory proposal, subject to the existing approval queue. |
| API keys | Sent only to the provider they belong to, in its auth header. |

If a cloud chat would need memory context and that consent is off, NOVA sends the chat **without** memories and shows a small note ("Memories not shared with cloud models").

Allowing tasks to use cloud models is a possible later phase. It needs its own design because task prompts can contain file contents and command output.

## 7. Consent and configuration

### Privacy categories (`nova-privacy`)

Two new **external** categories, both off by default and both shown in the first-run privacy screen and in Settings → Privacy:

- `cloud_models`: "Use cloud AI providers. Messages in chats that use a cloud model are sent to that provider."
- `cloud_memory_context`: "Share relevant memories with cloud models." Only meaningful when `cloud_models` is on.

Withdrawing consent (including "Withdraw all") immediately removes every cloud provider from the registry and cancels an in-flight cloud chat.

### Provider settings and keys

Two files in a new owner-only `providers/` data directory, created with the existing `nova_platform::fs` helpers (`create_private_dir`, `write_private_file`, `read_private_file`):

- `providers.toml` holds non-secret settings: id, kind, label, enabled, base URL (custom only), `max_tokens`. It is listed by the startup check like the other data folders.
- `provider-keys.toml` holds the API keys only, mode 0600 and checked with `require_private_file` on every load, the same as the agent token today.

Keys are **not** stored in `nova-agent.toml`, so sharing or backing up the main config never leaks them. An OS keyring (Secret Service, Windows Credential Manager) would be nicer but needs a new dependency. It's noted as a follow-up and not part of v1.

## 8. API

New routes on the agent, all behind a **new `providers` permission** in `nova-server/src/permissions.rs`. It is not granted to existing clients by default, so remote clients cannot read or change providers unless explicitly allowed:

| Route | Purpose |
|---|---|
| `GET /v1/providers` | List providers: kind, label, enabled, base URL, `key_set: bool`, `key_hint: "…a1b2"`, last status. **Never** returns the key. |
| `PUT /v1/providers/:id` | Create or update settings, and optionally set a new key (write-only field). |
| `DELETE /v1/providers/:id/key` | Forget the stored key. |
| `DELETE /v1/providers/:id` | Remove a custom provider. |
| `POST /v1/providers/:id/test` | Call the provider's model list with the stored key; return ok/error (auth, network, TLS). |

Existing routes change only additively:

- `GET /v1/models` adds an optional `?scope=all` that includes cloud models. The default stays local-only, so older clients see exactly what they do today.
- `POST /v1/chat` accepts prefixed model ids. Its SSE stream adds `provider` and `location` to `chunk` events, plus a `cloud_notice` event when memories were withheld.

Desktop IPC needs no change, since it already dispatches these HTTP routes in-process. The webview CSP is unchanged too: **the engine**, not the webview, talks to providers.

## 9. User interface

1. **Settings → Model providers** (new section, next to "Model management"):
   - Ollama is shown first as "Local (always on)".
   - Cards for Anthropic and OpenAI, plus "Add OpenAI-compatible service".
   - Each card has an enable switch, an API key field (password input, write-only, showing "Key saved …a1b2" afterwards), **Test connection**, and **Forget key**.
   - If `cloud_models` consent is off, the section shows one explanation and a button that turns the consent on. The cards stay disabled until then.
2. **Chat model picker**: models are grouped "On this computer" and "Cloud · Anthropic / OpenAI / …". Cloud entries carry a small cloud badge.
3. **Chat composer**: while a cloud model is selected, a persistent line reads "Messages in this chat are sent to Anthropic." The first send to a cloud provider in a conversation asks for a one-time confirmation.
4. **Messages**: each assistant reply shows the model and a cloud badge when it came from a cloud provider.
5. **Startup check**: adds a "Cloud providers" row only when at least one is enabled. Its state is OK, Warning (key rejected or provider unreachable), or hidden. It is never an error, because NOVA works fully without the cloud.

As built in phase 3:

- The section is called **Settings → Cloud providers** and sits after "Model management", which already shows Ollama, so Ollama has no separate card. Cards can be set up while consent is off (nothing is contacted); only **Test connection** waits for consent.
- The picker keeps a local model as the default and never switches to a cloud model on its own. When cloud consent is withdrawn, cloud models leave the picker and the selection falls back to a local model.
- The startup row reads saved settings only (enabled, key present) and never contacts a provider at launch, so "key rejected" and "unreachable" are reported by **Test connection** and by chat errors instead.
- Remote client credentials gain a `providers` permission checkbox in Settings → Deployment.

## 10. Security notes

- **Keys stay out of output.** They are never logged: provider structs implement `Debug` with the key redacted, and error messages are built without request headers.
- **TLS** uses the shared rustls `OutboundPolicy`: built-in roots, an optional custom CA, and no plaintext to remote hosts.
- **No silent fallback.** A cloud error never retries on another provider, and a local error never retries in the cloud.
- **Rate limits and timeouts.** A 429 error is surfaced to the user rather than retried in a loop. Requests have a connect timeout and an overall timeout. Cancellation reuses the existing `active_task` abort.
- **Docs to update:** `security.md` (threat model, what leaves the machine) and `api.md` (routes, permission).
- **Public copy to update:** the README and website change "Nothing is sent to the cloud" to "Local by default. Cloud providers are optional and off until you turn them on."

## 11. Testing

All automated tests run without real keys or network access:

- **Parsers**: unit tests for the SSE parser and the Anthropic and OpenAI stream decoders. They use recorded-shape fixtures: multi-chunk lines, `[DONE]`, error events, and split UTF-8.
- **Providers**: end-to-end tests against a tiny loopback mock server (tokio `TcpListener`, no new dependency). They cover streaming, 401 → `Auth`, 429 → `RateLimited`, timeouts, and cancellation.
- **Registry**: tests for prefix resolution, plain names → Ollama, disabled provider → refused, and consent withdrawal removing providers.
- **Storage**: the key file is 0600, startup refuses an unsafe key file, the API never echoes keys, and `Debug` output is redacted.
- **Permissions**: `/v1/providers*` maps to `providers` and is denied to clients without it.
- **Chat**: memory context is withheld from cloud models unless `cloud_memory_context` is on, and the `cloud_notice` event is sent.
- **Frontend**: tests for model grouping and badges, the composer notice, and the settings form never displaying a stored key.
- **Manual**: one smoke test with a real key per provider, done by the user and not in CI.

`npm run test:all` must stay green after every phase.

## 12. Delivery plan

Each phase is one reviewable commit and leaves NOVA working.

1. **Provider clients.** Add `sse.rs`, `anthropic.rs`, and `openai.rs`, the new `ProviderError` variants, and their tests. Nothing is wired in yet, so there's no behaviour change.
2. **Registry, storage, consent.** Multi-provider `ModelRegistry`, the `providers/` files, the two privacy categories, the `/v1/providers` routes plus permission, and chat routing with memory withholding. Tests for each.
3. **User interface.** The Settings section, picker grouping, composer notice, reply badges, and startup row.
4. **Docs and public copy.** `security.md`, `api.md`, `installation.md`, the README, and the website.

## 13. Decisions needed

1. **Scope:** is chat-only for cloud models in v1 acceptable, with tasks and the intelligence core staying local?
2. **Key storage:** is an owner-only file acceptable for v1, with OS keyring support later?
3. **Memories:** should "Share memories with cloud models" exist at all, or should memories simply never go to the cloud?
4. **Providers at launch:** Anthropic, OpenAI and generic OpenAI-compatible. Should any other provider (for example Google Gemini, which has its own API format) be first-class in v1?

## 14. OpenRouter as a built-in provider

OpenRouter always worked as an OpenAI-compatible service, but users had to know its address, and three things were wrong for it:

- **Key check.** Its model list is public and answers `200` even for a made-up key, so **Test connection** passed with a wrong key. The `ModelProvider::check_key` method (a no-op elsewhere) now calls `GET /key` first.
- **Errors.** Its `402`, `403` and `404` are often about credits, moderation or budget limits, or no host that supports tools. NOVA shows OpenRouter's explanation instead of "key rejected" or "model not found".
- **Hundreds of models.** The chat picker gets a search box above 30 models. The selected model always stays in the list.

Other decisions:

- Entries people added by hand as `custom:openrouter` are left alone, so their saved chats keep working. They can be removed in Settings once the built-in card has a key.
- Models report a `tools` capability when OpenRouter lists tool support. The interface does not use it yet.
- NOVA does not send OpenRouter's optional `HTTP-Referer` and `X-Title` headers, which would publicly attribute usage to the app.
- Untouched built-in providers are no longer written to `providers.toml`. Older versions refuse a file with ids they don't know, so going back to 0.4.0 after setting up OpenRouter needs its entry removed from that file first.
