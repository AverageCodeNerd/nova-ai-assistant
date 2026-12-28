import { useEffect, useState } from "react";
import { Button } from "@/components/ui/Button";
import { Toggle } from "@/components/ui/Toggle";
import { useAgent } from "@/state/AgentContext";
import { usePrivacy } from "@/state/PrivacyContext";
import { useUpdates } from "@/state/UpdateContext";
import { isDesktopRuntime } from "@/services/novaTransport";
import {
  choicesFromStatus,
  type ConsentChoicesPayload,
} from "@/types/privacy";
import "./PrivacyGate.css";
import { AppLogo } from "@/components/ui/AppLogo";

export function PrivacyGate({ children }: { children: React.ReactNode }) {
  const { connected } = useAgent();
  const { status, loading, setup } = usePrivacy();
  const [choices, setChoices] = useState<ConsentChoicesPayload>(() =>
    choicesFromStatus({
      setup_complete: false,
      categories: [],
    })
  );
  const { enabled: updatesEnabled, setEnabled: setUpdatesEnabled } = useUpdates();
  const [updates, setUpdates] = useState(updatesEnabled);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (status) setChoices(choicesFromStatus(status));
  }, [status]);

  const blocked = connected && !loading && status !== null && !status.setup_complete;
  if (!blocked) return <>{children}</>;

  const submit = async () => {
    setSaving(true);
    setError(null);
    try {
      setUpdatesEnabled(updates);
      await setup(choices);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : "Could not save privacy choices");
    } finally {
      setSaving(false);
    }
  };

  const toggle = (key: keyof ConsentChoicesPayload) => (next: boolean) => {
    setChoices((current) => ({ ...current, [key]: next }));
  };

  return (
    <div className="privacy-gate" role="dialog" aria-modal="true" aria-label="Privacy setup">
      <div className="privacy-gate-card">
        <div className="privacy-gate-heading">
          <AppLogo className="privacy-gate-logo" alt="" />
          <div>
            <h1>Privacy choices</h1>
            <p>
              NOVA runs locally. Choose what it may remember and analyze. Every external
              category starts off, and NOVA contains no built-in upload or telemetry endpoint.
              Cloud AI providers are optional and only used for chats where you pick a cloud model.
              Your chats are saved on this computer; you can turn that off in Settings → Chats.
            </p>
          </div>
        </div>

        <div className="privacy-gate-list">
          <label className="privacy-gate-row">
            <div>
              <div className="privacy-gate-label">Local memory</div>
              <div className="privacy-gate-desc">
                Remember useful conversation details in the local database.
              </div>
            </div>
            <Toggle checked={choices.local_memory} onChange={toggle("local_memory")} label="Local memory" />
          </label>
          <label className="privacy-gate-row">
            <div>
              <div className="privacy-gate-label">Local improvement analysis</div>
              <div className="privacy-gate-desc">
                Count local runtime signals and propose non-security tuning changes. Nothing is applied automatically.
              </div>
            </div>
            <Toggle
              checked={choices.improvement_analysis}
              onChange={toggle("improvement_analysis")}
              label="Local improvement analysis"
            />
          </label>
          <label className="privacy-gate-row">
            <div>
              <div className="privacy-gate-label">Bug reports (external, default off)</div>
              <div className="privacy-gate-desc">Consent only. No transmission target is built in.</div>
            </div>
            <Toggle
              checked={choices.external_bug_reports}
              onChange={toggle("external_bug_reports")}
              label="Bug report consent"
            />
          </label>
          <label className="privacy-gate-row">
            <div>
              <div className="privacy-gate-label">Usage analytics (external, default off)</div>
              <div className="privacy-gate-desc">Consent only. NOVA does not send cloud telemetry.</div>
            </div>
            <Toggle
              checked={choices.external_usage_analytics}
              onChange={toggle("external_usage_analytics")}
              label="Usage analytics consent"
            />
          </label>
          <label className="privacy-gate-row">
            <div>
              <div className="privacy-gate-label">Model feedback (external, default off)</div>
              <div className="privacy-gate-desc">Consent only. No upload endpoint is built in.</div>
            </div>
            <Toggle
              checked={choices.external_model_feedback}
              onChange={toggle("external_model_feedback")}
              label="Model feedback consent"
            />
          </label>
          <label className="privacy-gate-row">
            <div>
              <div className="privacy-gate-label">Improvement sharing (external, default off)</div>
              <div className="privacy-gate-desc">Consent only. Local proposals are never transmitted automatically.</div>
            </div>
            <Toggle
              checked={choices.external_improvement_sharing}
              onChange={toggle("external_improvement_sharing")}
              label="Improvement sharing consent"
            />
          </label>
          <label className="privacy-gate-row">
            <div>
              <div className="privacy-gate-label">Cloud AI providers (external, default off)</div>
              <div className="privacy-gate-desc">
                Lets chats use Claude, ChatGPT, OpenRouter, or another service you connect with your own API key.
                Only chats where you choose a cloud model are sent, and only to that provider.
              </div>
            </div>
            <Toggle
              checked={choices.cloud_models}
              onChange={(next) =>
                setChoices((current) => ({
                  ...current,
                  cloud_models: next,
                  cloud_memory_context: next ? current.cloud_memory_context : false,
                }))
              }
              label="Cloud AI providers consent"
            />
          </label>
          <label className="privacy-gate-row">
            <div>
              <div className="privacy-gate-label">Share memories with cloud models (external, default off)</div>
              <div className="privacy-gate-desc">
                Sends relevant memories along with cloud chats. When off, memories stay on this computer.
              </div>
            </div>
            <Toggle
              checked={choices.cloud_memory_context}
              disabled={!choices.cloud_models}
              onChange={toggle("cloud_memory_context")}
              label="Share memories with cloud models consent"
            />
          </label>
          {isDesktopRuntime() && (
            <label className="privacy-gate-row">
              <div>
                <div className="privacy-gate-label">Check for updates (default on)</div>
                <div className="privacy-gate-desc">
                  At start-up and once a day, NOVA downloads a small version file from GitHub so it can
                  offer updates. Nothing about you is sent, and nothing installs without your click.
                </div>
              </div>
              <Toggle checked={updates} onChange={setUpdates} label="Check for updates automatically" />
            </label>
          )}
        </div>

        {error && <div className="privacy-gate-error">{error}</div>}
        <div className="privacy-gate-actions">
          <Button variant="primary" disabled={saving} onClick={() => void submit()}>
            {saving ? "Saving…" : "Save choices and continue"}
          </Button>
        </div>
        <p className="privacy-gate-note">
          You can change or withdraw any category later in Settings. Withdrawal takes effect immediately.
        </p>
      </div>
    </div>
  );
}
