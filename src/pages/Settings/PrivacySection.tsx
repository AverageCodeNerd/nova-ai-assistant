import { useState } from "react";
import { Badge } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Toggle } from "@/components/ui/Toggle";
import { useAgent } from "@/state/AgentContext";
import { usePrivacy } from "@/state/PrivacyContext";
import "./PrivacySection.css";

export function PrivacySection() {
  const { connected } = useAgent();
  const { status, error, set, withdrawAll } = usePrivacy();
  const [actionError, setActionError] = useState<string | null>(null);

  const act = async (action: () => Promise<unknown>) => {
    setActionError(null);
    try {
      await action();
    } catch (caught) {
      setActionError(caught instanceof Error ? caught.message : "Privacy action failed");
    }
  };

  return (
    <section className="settings-section" id="sec-privacy">
      <h2 className="settings-section-title">Privacy & consent</h2>
      <p className="settings-section-desc">
        Each category is independent and stored locally. NOVA has no telemetry endpoint; the only
        thing it ever sends out is a chat with a cloud model you set up and choose, and only when
        "Cloud AI providers" is on. Withdrawal is immediate and stops a cloud reply in progress.
      </p>

      <div className="settings-row">
        <div>
          <div className="settings-row-label">First-launch setup</div>
          <div className="settings-row-desc">
            {status?.setup_complete
              ? "Complete. All consent choices can be changed below."
              : "Pending. Finish the privacy screen to enable optional local features."}
          </div>
        </div>
        <Badge tone={status?.setup_complete ? "success" : "warning"}>
          {status?.setup_complete ? "Complete" : "Pending"}
        </Badge>
      </div>

      <div className="privacy-list">
        {(status?.categories ?? []).map((category) => (
          <div key={category.id} className="privacy-item">
            <div className="privacy-item-main">
              <div className="privacy-item-title">
                {category.label}
                {category.external && <Badge tone="neutral">External</Badge>}
              </div>
              <div className="settings-row-desc">{category.description}</div>
              <div className="privacy-item-meta">
                {category.effective ? "Active" : category.enabled ? "Granted but setup incomplete" : "Off"}
              </div>
            </div>
            <Toggle
              checked={category.effective}
              disabled={!connected || !status?.setup_complete}
              onChange={(next) => void act(() => set(category.id, next))}
              label={`${category.label} consent`}
            />
          </div>
        ))}
      </div>

      {(error || actionError) && (
        <div className="privacy-error">{actionError ?? error}</div>
      )}
      <div className="privacy-actions">
        <Button
          variant="secondary"
          size="sm"
          disabled={!connected || !status?.setup_complete}
          onClick={() => {
            if (
              window.confirm(
                "Withdraw every consent category immediately? Local memory capture and improvement analysis will stop."
              )
            ) {
              void act(() => withdrawAll());
            }
          }}
        >
          Withdraw all consent
        </Button>
      </div>
    </section>
  );
}
