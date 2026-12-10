// Transport selection for embedded desktop operation and remote dashboards.
// The embedded path dispatches through Tauri into the in-process NOVA engine;
// it never opens a localhost HTTP listener and never exposes an auth token.

export type RuntimeMode = "embedded" | "remote";

export interface TransportEvent {
  kind: string;
  message: string;
  timestamp: number;
}

export interface TransportResponse {
  status: number;
  body: string;
}

interface ConnectionState {
  mode: RuntimeMode;
  baseUrl: string;
  token: string | null;
}

const defaultBaseUrl =
  (import.meta.env.VITE_AGENT_URL as string | undefined) ?? "http://127.0.0.1:8765";

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const state: ConnectionState = {
  mode: inTauri() ? "embedded" : "remote",
  baseUrl: defaultBaseUrl.replace(/\/$/, ""),
  token: null,
};

// Incremented only when the effective target or credential changes. Event
// streams use this to reconnect immediately instead of waiting for backoff.
let configVersion = 0;

export function isDesktopRuntime(): boolean {
  return inTauri();
}

export function connectionMode(): RuntimeMode {
  return state.mode;
}

export function connectionBaseUrl(): string {
  return state.baseUrl;
}

export function connectionConfigVersion(): number {
  return configVersion;
}

export function connectionToken(): string | null {
  if (state.token) return state.token;
  // Build-time credentials are never accepted; tokens are session-only and
  // must be entered through the dashboard connection controls.
  return null;
}

export interface ConnectionOptions {
  mode?: RuntimeMode;
  baseUrl?: string;
  token?: string | null;
}

export function configureAgentConnection(options: ConnectionOptions): void {
  const nextMode = options.mode ?? state.mode;
  const nextBaseUrl =
    options.baseUrl !== undefined
      ? options.baseUrl.trim().replace(/\/$/, "")
      : state.baseUrl;
  const nextToken = options.token !== undefined ? options.token || null : state.token;

  if (
    nextMode !== state.mode ||
    nextBaseUrl !== state.baseUrl ||
    nextToken !== state.token
  ) {
    configVersion += 1;
  }
  state.mode = nextMode;
  state.baseUrl = nextBaseUrl;
  state.token = nextToken;
}

async function invokeTransport(
  command: string,
  args: Record<string, unknown>
): Promise<unknown> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke(command, args);
}

/** Whether the in-process engine started (desktop only). */
export async function engineStartup(): Promise<unknown> {
  return invokeTransport("nova_engine_startup", {});
}

/** Try to start the in-process engine again after a failed start. */
export async function retryEngineStartup(): Promise<unknown> {
  return invokeTransport("nova_retry_engine_startup", {});
}

async function embeddedRequest(
  method: string,
  path: string,
  body?: string
): Promise<TransportResponse> {
  return (await invokeTransport("nova_request", {
    method,
    path,
    body: body ?? null,
  })) as TransportResponse;
}

export async function transportRequest(
  path: string,
  init: RequestInit = {}
): Promise<TransportResponse> {
  const method = init.method ?? "GET";
  const body = typeof init.body === "string" ? init.body : undefined;
  if (state.mode === "embedded" && inTauri()) {
    return embeddedRequest(method, path, body);
  }
  const headers = new Headers(init.headers);
  if (body) headers.set("Content-Type", "application/json");
  const token = connectionToken();
  if (token) headers.set("Authorization", `Bearer ${token}`);
  const response = await fetch(`${state.baseUrl}${path}`, { ...init, headers });
  return { status: response.status, body: await response.text() };
}

export async function transportStream(
  path: string,
  body: string,
  onChunk: (chunk: string) => void
): Promise<void> {
  const { Channel } = await import("@tauri-apps/api/core");
  const channel = new Channel<string>();
  channel.onmessage = (chunk) => onChunk(String(chunk));
  await invokeTransport("nova_stream", {
    method: "POST",
    path,
    body,
    channel,
  });
}

export interface EventSubscription {
  close: () => void;
}

export async function transportSubscribeEvents(
  onEvent: (event: TransportEvent) => void,
  onState: (connected: boolean) => void
): Promise<EventSubscription> {
  const { Channel } = await import("@tauri-apps/api/core");
  const channel = new Channel<string>();
  channel.onmessage = (message) => {
    try {
      onEvent(JSON.parse(String(message)) as TransportEvent);
    } catch {
      // Ignore malformed events rather than tearing down the subscription.
    }
  };
  const id = (await invokeTransport("nova_events", { channel })) as number;
  onState(true);
  return {
    close: () => {
      void invokeTransport("nova_unsubscribe_events", { id }).catch(() => undefined);
      onState(false);
    },
  };
}
