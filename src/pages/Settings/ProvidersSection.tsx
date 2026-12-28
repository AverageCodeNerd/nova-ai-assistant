import { useCallback, useEffect, useState } from "react";
import { Badge, type BadgeTone } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Toggle } from "@/components/ui/Toggle";
import {
  forgetProviderKey,
  getProviders,
  removeProvider,
  testProvider,
  updateProvider,
} from "@/services/agentService";
import { customProviderId } from "@/services/cloudModels";
import { useAgent } from "@/state/AgentContext";
import { usePrivacy } from "@/state/PrivacyContext";
import { isPrivacyEventKind } from "@/types/privacy";
import type { ProviderUpdatePayload, ProviderWire, ProvidersStatusWire } from "@/types/providers";
import "./ProvidersSection.css";

const KIND_TEXT: Record<ProviderWire["kind"], string> = {
  anthropic: "Claude models · API key from console.anthropic.com",
  openai: "ChatGPT models · API key from platform.openai.com",
  openrouter: "Hundreds of models from many companies with one key · API key from openrouter.ai/keys",
  openai_compatible: "OpenAI-compatible service",
};

function providerState(p: ProviderWire): { tone: BadgeTone; text: string } {
  if (p.error) return { tone: "error", text: "Error" };
  if (p.active) return { tone: "success", text: "On" };
  if (!p.ready) return { tone: "warning", text: "Needs API key" };
  return { tone: "neutral", text: "Off" };
}

const errorText = (caught: unknown, fallback: string) =>
  caught instanceof Error ? caught.message : fallback;

export function ProvidersSection() {
  const { connected, lastEvent } = useAgent();
  const { status: privacy, set: setConsentCategory } = usePrivacy();
  const [data, setData] = useState<ProvidersStatusWire | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [message, setMessage] = useState<{ tone: "error" | "ok"; text: string } | null>(null);

  const refresh = useCallback(async () => {
    const wire = await getProviders();
    setData(wire);
    setLoadFailed(wire === null);
  }, []);

  useEffect(() => {
    if (connected) void refresh();
  }, [connected, refresh]);

  useEffect(() => {
    if (!lastEvent) return;
    if (lastEvent.kind.startsWith("providers.") || isPrivacyEventKind(lastEvent.kind)) void refresh();
  }, [lastEvent, refresh]);

  const run = async (action: () => Promise<unknown>, okText?: string) => {
    setMessage(null);
    try {
      await action();
      if (okText) setMessage({ tone: "ok", text: okText });
    } catch (caught) {
      setMessage({ tone: "error", text: errorText(caught, "Provider request failed") });
    } finally {
      await refresh();
    }
  };

  const allowCloud = () => {
    if (
      window.confirm(
        "Allow NOVA to send chat messages to cloud AI providers you set up?\n\n" +
          "Only chats where you pick a cloud model are sent, and only to that provider. " +
          "Memories stay on this computer unless you also allow that. You can turn this off at any time."
      )
    ) {
      void run(() => setConsentCategory("cloud_models", true));
    }
  };

  const setupDone = Boolean(privacy?.setup_complete);

  return (
    <section className="settings-section" id="sec-providers">
      <h2 className="settings-section-title">Cloud model providers</h2>
      <p className="settings-section-desc">
        Optional. NOVA runs on local models by default. Connect Claude, ChatGPT, OpenRouter, or another
        OpenAI-compatible service with your own API key (billed by that provider, not a ChatGPT Plus
        or Claude Pro subscription). Keys are stored in an owner-only file on this computer and are
        never shown again.
      </p>

      {!connected && <div className="settings-hint">Agent unavailable.</div>}
      {connected && loadFailed && <div className="providers-message providers-message-error">Provider settings unavailable.</div>}

      {data && !data.cloud_models_allowed && (
        <div className="providers-consent">
          <div>
            <div className="settings-row-label">Cloud AI providers are off</div>
            <div className="settings-row-desc">
              {setupDone
                ? "You can set up providers now; nothing is sent until you allow cloud providers."
                : "Finish the privacy setup first."}
            </div>
          </div>
          <Button variant="primary" size="sm" disabled={!setupDone} onClick={allowCloud}>
            Allow cloud providers
          </Button>
        </div>
      )}

      {data && data.cloud_models_allowed && (
        <div className="providers-consent providers-consent-on">
          <div className="settings-row-desc">
            Cloud providers are allowed. Memories are{" "}
            <strong>{data.cloud_memory_allowed ? "shared" : "not shared"}</strong> with cloud models.
            Change either in Privacy.
          </div>
        </div>
      )}

      {data && (
        <div className="providers-list">
          {data.providers.map((p) => (
            <ProviderCard key={p.id} provider={p} cloudAllowed={data.cloud_models_allowed} run={run} />
          ))}
        </div>
      )}

      {data && <AddCustomProvider run={run} existing={data.providers.map((p) => p.id)} />}

      {message && (
        <div className={`providers-message providers-message-${message.tone}`} role="status">
          {message.text}
        </div>
      )}
    </section>
  );
}

type Run = (action: () => Promise<unknown>, okText?: string) => Promise<void>;

function ProviderCard({ provider: p, cloudAllowed, run }: { provider: ProviderWire; cloudAllowed: boolean; run: Run }) {
  const [key, setKey] = useState("");
  const [baseUrl, setBaseUrl] = useState(p.base_url);
  const custom = p.kind === "openai_compatible";
  const state = providerState(p);

  useEffect(() => setBaseUrl(p.base_url), [p.base_url]);

  const save = () => {
    const payload: ProviderUpdatePayload = {};
    if (key.trim()) payload.api_key = key.trim();
    if (custom && baseUrl.trim() && baseUrl.trim() !== p.base_url) payload.base_url = baseUrl.trim();
    if (Object.keys(payload).length === 0) return;
    void run(async () => {
      await updateProvider(p.id, payload);
      setKey("");
    }, `${p.label} saved.`);
  };

  const test = () =>
    void run(async () => {
      const result = await testProvider(p.id);
      if (!result.ok) throw new Error(`${p.label}: ${result.error ?? "connection failed"}`);
    }, `${p.label} is reachable.`);

  const dirty = key.trim() !== "" || (custom && baseUrl.trim() !== p.base_url);

  return (
    <div className="provider-card">
      <div className="provider-card-head">
        <div className="provider-card-title">
          <span>{p.label}</span>
          <Badge tone={state.tone}>{state.text}</Badge>
        </div>
        <Toggle
          checked={p.enabled}
          onChange={(next) => void run(() => updateProvider(p.id, { enabled: next }))}
          label={`Use ${p.label}`}
        />
      </div>
      <div className="settings-row-desc">
        {KIND_TEXT[p.kind]}
        {custom ? ` · ${p.base_url}` : ""}
      </div>
      <div className="provider-card-meta">
        {p.key_set ? `API key saved (${p.key_hint ?? "hidden"})` : "No API key saved"}
        {p.error ? ` · ${p.error}` : ""}
      </div>

      <div className="provider-card-form">
        {custom && (
          <Input
            label="Service address"
            value={baseUrl}
            onChange={(e) => setBaseUrl(e.target.value)}
            placeholder="https://example.com/v1"
            spellCheck={false}
          />
        )}
        <Input
          label={p.key_set ? "Replace API key" : "API key"}
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={key}
          onChange={(e) => setKey(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") save();
          }}
          placeholder={p.key_set ? "Leave empty to keep the saved key" : "Paste your API key"}
        />
      </div>

      <div className="provider-card-actions">
        <Button variant="primary" size="sm" disabled={!dirty} onClick={save}>
          Save
        </Button>
        <Button
          variant="secondary"
          size="sm"
          disabled={!cloudAllowed || !p.ready}
          title={cloudAllowed ? undefined : "Allow cloud providers first"}
          onClick={test}
        >
          Test connection
        </Button>
        {p.key_set && (
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              if (window.confirm(`Delete the saved ${p.label} API key from this computer?`)) {
                void run(() => forgetProviderKey(p.id), `${p.label} key deleted.`);
              }
            }}
          >
            Forget key
          </Button>
        )}
        {custom && (
          <Button
            variant="danger"
            size="sm"
            onClick={() => {
              if (window.confirm(`Remove ${p.label} and its saved key?`)) {
                void run(() => removeProvider(p.id), `${p.label} removed.`);
              }
            }}
          >
            Remove
          </Button>
        )}
      </div>
    </div>
  );
}

function AddCustomProvider({ run, existing }: { run: Run; existing: string[] }) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [key, setKey] = useState("");
  const id = customProviderId(name);
  const taken = id !== null && existing.includes(id);

  if (!open) {
    return (
      <div className="providers-add-toggle">
        <Button variant="secondary" size="sm" onClick={() => setOpen(true)}>
          Add OpenAI-compatible service
        </Button>
        <span className="settings-hint">Groq, Mistral, Together, LM Studio, and others.</span>
      </div>
    );
  }

  const add = () => {
    if (!id || taken) return;
    const payload: ProviderUpdatePayload = { label: name.trim(), base_url: baseUrl.trim(), enabled: true };
    if (key.trim()) payload.api_key = key.trim();
    void run(async () => {
      await updateProvider(id, payload);
      setName("");
      setBaseUrl("");
      setKey("");
      setOpen(false);
    }, `${name.trim()} added.`);
  };

  return (
    <div className="provider-card provider-add">
      <div className="provider-card-title">Add OpenAI-compatible service</div>
      <div className="provider-card-form">
        <Input label="Name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Groq" maxLength={60} />
        <Input
          label="Service address"
          value={baseUrl}
          onChange={(e) => setBaseUrl(e.target.value)}
          placeholder="https://api.groq.com/openai/v1"
          spellCheck={false}
        />
        <Input
          label="API key (optional for a service on this computer)"
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={key}
          onChange={(e) => setKey(e.target.value)}
        />
      </div>
      {taken && <div className="providers-message providers-message-error">A service with this name already exists.</div>}
      <div className="provider-card-actions">
        <Button variant="primary" size="sm" disabled={!id || taken || !baseUrl.trim()} onClick={add}>
          Add service
        </Button>
        <Button variant="ghost" size="sm" onClick={() => setOpen(false)}>
          Cancel
        </Button>
      </div>
    </div>
  );
}
