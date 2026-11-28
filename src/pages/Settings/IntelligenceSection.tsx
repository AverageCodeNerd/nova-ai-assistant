import { useEffect, useState } from "react";
import { Badge } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Toggle } from "@/components/ui/Toggle";
import { updateIntelligenceSettings } from "@/services/agentService";
import { useAgent } from "@/state/AgentContext";
import { useIntelligence } from "@/state/IntelligenceContext";
import {
  ROUTING_TASK_KINDS,
  routingTaskKindLabel,
  type IntelligenceConfig,
  type IntelligenceSettingsPatch,
} from "@/types/intelligence";
import "./IntelligenceSection.css";

interface FormState {
  routing_enabled: boolean;
  default_model: string;
  preferred_models: Record<string, string>;
  context_budget_tokens: string;
  context_reserve_tokens: string;
  max_concurrent_agents: string;
  max_delegation_depth: string;
  max_delegation_duration_ms: string;
  max_model_calls_per_task: string;
  verification_retry_limit: string;
  verification_timeout_ms: string;
  learning_enabled: boolean;
}

function formFromConfig(config: IntelligenceConfig | null): FormState {
  return {
    routing_enabled: config?.routing_enabled ?? true,
    default_model: config?.default_model ?? "",
    preferred_models: config?.preferred_models ?? {},
    context_budget_tokens: String(config?.context_budget_tokens ?? 8192),
    context_reserve_tokens: String(config?.context_reserve_tokens ?? 1024),
    max_concurrent_agents: String(config?.max_concurrent_agents ?? 3),
    max_delegation_depth: String(config?.max_delegation_depth ?? 2),
    max_delegation_duration_ms: String(config?.max_delegation_duration_ms ?? 600000),
    max_model_calls_per_task: String(config?.max_model_calls_per_task ?? 8),
    verification_retry_limit: String(config?.verification_retry_limit ?? 2),
    verification_timeout_ms: String(config?.verification_timeout_ms ?? 30000),
    learning_enabled: config?.learning_enabled ?? true,
  };
}

export function IntelligenceSection() {
  const { connected } = useAgent();
  const { config, status, refresh } = useIntelligence();
  const [form, setForm] = useState<FormState>(() => formFromConfig(null));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);

  const configSignature = JSON.stringify(config ?? null);
  useEffect(() => {
    setForm(formFromConfig(config));
  }, [configSignature]);

  const setField = <K extends keyof FormState>(key: K, value: FormState[K]) => {
    setSaved(false);
    setForm((previous) => ({ ...previous, [key]: value }));
  };

  const number = (value: string, label: string, minimum: number): number | null => {
    const parsed = Number(value);
    if (!Number.isInteger(parsed) || parsed < minimum) {
      throw new Error(`${label} must be a whole number of at least ${minimum}.`);
    }
    return parsed;
  };

  const save = async () => {
    if (!connected || !config) {
      setError("Agent unavailable. Start NOVA to change intelligence settings.");
      return;
    }
    setSaving(true);
    setError(null);
    setSaved(false);
    try {
      const preferredModels: Record<string, string> = {};
      for (const kind of ROUTING_TASK_KINDS) {
        const model = form.preferred_models[kind]?.trim();
        if (model) preferredModels[kind] = model;
      }
      const patch: IntelligenceSettingsPatch = {
        routing_enabled: form.routing_enabled,
        default_model: form.default_model.trim() || null,
        preferred_models: preferredModels,
        context_budget_tokens: number(form.context_budget_tokens, "Context budget", 2048) ?? config.context_budget_tokens,
        context_reserve_tokens: number(form.context_reserve_tokens, "Context reserve", 0) ?? config.context_reserve_tokens,
        max_concurrent_agents: number(form.max_concurrent_agents, "Concurrent agents", 1) ?? config.max_concurrent_agents,
        max_delegation_depth: number(form.max_delegation_depth, "Delegation depth", 0) ?? config.max_delegation_depth,
        max_delegation_duration_ms: number(form.max_delegation_duration_ms, "Delegation duration", 1000) ?? config.max_delegation_duration_ms,
        max_model_calls_per_task: number(form.max_model_calls_per_task, "Model calls per task", 1) ?? config.max_model_calls_per_task,
        verification_retry_limit: number(form.verification_retry_limit, "Verification retry limit", 0) ?? config.verification_retry_limit,
        verification_timeout_ms: number(form.verification_timeout_ms, "Verification timeout", 1000) ?? config.verification_timeout_ms,
        learning_enabled: form.learning_enabled,
      };
      await updateIntelligenceSettings(patch);
      await refresh();
      setSaved(true);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : "Could not save intelligence settings");
    } finally {
      setSaving(false);
    }
  };

  return (
    <section className="settings-section" id="sec-intelligence">
      <h2 className="settings-section-title">Intelligence core</h2>
      <p className="settings-section-desc">
        Local routing, bounded delegation, explicit decision requests, staged verification, and
        opt-in learning. Settings stay on this machine; the backend clamps values to safe ranges.
      </p>

      <div className="settings-row">
        <div>
          <div className="settings-row-label">Engine</div>
          <div className="settings-row-desc">
            {status?.provider_available
              ? `Provider online · ${status.decisions.outstanding} outstanding decision(s) · ${status.delegations.active} active agent(s)`
              : status?.provider_error
                ? status.provider_error
                : connected
                  ? "Checking local provider…"
                  : "Agent unavailable"}
          </div>
        </div>
        <Badge tone={connected && status ? "success" : "warning"}>
          {connected && status ? "Available" : "Unavailable"}
        </Badge>
      </div>

      <div className="settings-row">
        <div>
          <div className="settings-row-label">Automatic routing</div>
          <div className="settings-row-desc">Choose a local model from task kind and context budget.</div>
        </div>
        <Toggle
          checked={form.routing_enabled}
          disabled={!connected || saving}
          label="Automatic routing"
          onChange={(value) => setField("routing_enabled", value)}
        />
      </div>
      <Input
        label="Default model"
        value={form.default_model}
        disabled={!connected || saving}
        placeholder="Leave blank for automatic selection"
        onChange={(event) => setField("default_model", event.target.value)}
      />
      <div className="intelligence-preferred-grid">
        {ROUTING_TASK_KINDS.map((kind) => (
          <Input
            key={kind}
            label={`${routingTaskKindLabel(kind)} model`}
            value={form.preferred_models[kind] ?? ""}
            disabled={!connected || saving}
            placeholder="Automatic"
            onChange={(event) =>
              setField("preferred_models", { ...form.preferred_models, [kind]: event.target.value })
            }
          />
        ))}
      </div>

      <div className="intelligence-settings-grid">
        <Input
          label="Context budget (tokens)"
          type="number"
          value={form.context_budget_tokens}
          disabled={!connected || saving}
          onChange={(event) => setField("context_budget_tokens", event.target.value)}
        />
        <Input
          label="Context reserve (tokens)"
          type="number"
          value={form.context_reserve_tokens}
          disabled={!connected || saving}
          onChange={(event) => setField("context_reserve_tokens", event.target.value)}
        />
        <Input
          label="Verification retry limit"
          type="number"
          value={form.verification_retry_limit}
          disabled={!connected || saving}
          onChange={(event) => setField("verification_retry_limit", event.target.value)}
        />
        <Input
          label="Verification timeout (ms)"
          type="number"
          value={form.verification_timeout_ms}
          disabled={!connected || saving}
          onChange={(event) => setField("verification_timeout_ms", event.target.value)}
        />
        <Input
          label="Max concurrent agents"
          type="number"
          value={form.max_concurrent_agents}
          disabled={!connected || saving}
          onChange={(event) => setField("max_concurrent_agents", event.target.value)}
        />
        <Input
          label="Model calls per task"
          type="number"
          value={form.max_model_calls_per_task}
          disabled={!connected || saving}
          onChange={(event) => setField("max_model_calls_per_task", event.target.value)}
        />
        <Input
          label="Max delegation depth"
          type="number"
          value={form.max_delegation_depth}
          disabled={!connected || saving}
          onChange={(event) => setField("max_delegation_depth", event.target.value)}
        />
        <Input
          label="Max delegation duration (ms)"
          type="number"
          value={form.max_delegation_duration_ms}
          disabled={!connected || saving}
          onChange={(event) => setField("max_delegation_duration_ms", event.target.value)}
        />
      </div>

      <div className="settings-row">
        <div>
          <div className="settings-row-label">Learning from feedback</div>
          <div className="settings-row-desc">
            Retain local lessons from explicit feedback; memory proposals still need separate approval.
          </div>
        </div>
        <Toggle
          checked={form.learning_enabled}
          disabled={!connected || saving}
          label="Learning from feedback"
          onChange={(value) => setField("learning_enabled", value)}
        />
      </div>

      {error && <div className="settings-error">{error}</div>}
      {saved && <div className="intelligence-settings-saved">Intelligence settings saved.</div>}
      <div className="settings-actions">
        <Button variant="primary" size="sm" disabled={!connected || !config || saving} onClick={() => void save()}>
          {saving ? "Saving…" : "Save intelligence settings"}
        </Button>
        <span className="settings-hint">Changes apply immediately to new routing, delegation, and verification work.</span>
      </div>
    </section>
  );
}
