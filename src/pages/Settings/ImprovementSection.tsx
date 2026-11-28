import { useState } from "react";
import { Badge } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Select } from "@/components/ui/Select";
import { useAgent } from "@/state/AgentContext";
import { useAutomation } from "@/state/AutomationContext";
import { useImprovement } from "@/state/ImprovementContext";
import { usePrivacy } from "@/state/PrivacyContext";
import {
  metricLabel,
  proposalStatusLabel,
  proposalSummary,
  proposalTone,
  type ImprovementProposalWire,
} from "@/types/improvement";
import "./ImprovementSection.css";

export function ImprovementSection() {
  const { connected } = useAgent();
  const { status: automation } = useAutomation();
  const { status: privacy } = usePrivacy();
  const { status, proposals, metrics, targets, analyze, create, review, apply, rollback } =
    useImprovement();

  const [title, setTitle] = useState("");
  const [rationale, setRationale] = useState("");
  const [target, setTarget] = useState("");
  const [value, setValue] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const privacyAllowed =
    privacy?.categories.find((category) => category.id === "improvement_analysis")?.effective === true;
  const capabilityAllowed = automation?.effectiveCapabilities.improvement_analysis === true;
  const allowed = connected && privacyAllowed && capabilityAllowed;

  const act = async (action: () => Promise<unknown>) => {
    setActionError(null);
    try {
      await action();
    } catch (caught) {
      setActionError(caught instanceof Error ? caught.message : "Improvement action failed");
    }
  };

  const submit = async () => {
    setFormError(null);
    const parsed = Number(value);
    if (title.trim().length < 3 || rationale.trim().length < 3) {
      setFormError("Title and rationale must each be at least 3 characters.");
      return;
    }
    if (!target) {
      setFormError("Choose an allowlisted tuning target.");
      return;
    }
    if (!Number.isInteger(parsed)) {
      setFormError("Proposed value must be a whole number.");
      return;
    }
    setBusy(true);
    try {
      await create({
        title: title.trim(),
        rationale: rationale.trim(),
        target,
        proposed_value: parsed,
      });
      setTitle("");
      setRationale("");
      setTarget("");
      setValue("");
    } catch (caught) {
      setFormError(caught instanceof Error ? caught.message : "Could not create proposal");
    } finally {
      setBusy(false);
    }
  };

  const proposalActions = (proposal: ImprovementProposalWire) => {
    if (proposal.status === "proposed") {
      return (
        <>
          <Button variant="secondary" size="sm" disabled={!allowed} onClick={() => void act(() => review(proposal.id, true))}>
            Approve
          </Button>
          <Button variant="secondary" size="sm" disabled={!allowed} onClick={() => void act(() => review(proposal.id, false))}>
            Reject
          </Button>
        </>
      );
    }
    if (proposal.status === "approved") {
      return (
        <Button
          variant="primary"
          size="sm"
          disabled={!allowed}
          onClick={() => {
            if (
              window.confirm(
                `Apply this local override to ${proposal.target}? It will take effect after NOVA restarts and can be rolled back here.`
              )
            ) {
              void act(() => apply(proposal.id));
            }
          }}
        >
          Apply
        </Button>
      );
    }
    if (proposal.status === "applied") {
      return (
        <Button variant="secondary" size="sm" disabled={!allowed} onClick={() => void act(() => rollback(proposal.id))}>
          Roll back
        </Button>
      );
    }
    return null;
  };

  return (
    <section className="settings-section" id="sec-improvement">
      <h2 className="settings-section-title">Local improvement</h2>
      <p className="settings-section-desc">
        Proposals are derived only from local signals, require explicit approval, and can be rolled
        back. NOVA never edits its executable, prompts, security policies, permissions, or task
        approvals. Applying a tuning override takes effect after restart.
      </p>

      <div className="settings-row">
        <div>
          <div className="settings-row-label">Engine</div>
          <div className="settings-row-desc">
            {status
              ? `${status.total} proposals · ${status.proposed} proposed · ${status.approved} approved · ${status.applied} applied`
              : "Unavailable or locked"}
          </div>
        </div>
        <Badge tone={allowed ? "success" : "warning"}>
          {allowed ? "Available" : "Consent or mode required"}
        </Badge>
      </div>

      <div className="improvement-metrics">
        {metrics.length === 0 ? (
          <p className="improvement-empty">No local improvement signals recorded.</p>
        ) : (
          metrics.map((metric) => (
            <div key={metric.name} className="improvement-metric">
              <span>{metricLabel(metric.name)}</span>
              <strong>{metric.value}</strong>
            </div>
          ))
        )}
      </div>

      <div className="improvement-actions">
        <Button variant="secondary" size="sm" disabled={!allowed} onClick={() => void act(() => analyze())}>
          Analyze local signals
        </Button>
      </div>

      <div className="improvement-create">
        <Input label="Title" value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Longer local timeout" />
        <Input
          label="Rationale"
          value={rationale}
          onChange={(e) => setRationale(e.target.value)}
          placeholder="Explain the local evidence"
        />
        <div className="improvement-grid">
          <Select label="Allowlisted target" value={target} onChange={(e) => setTarget(e.target.value)}>
            <option value="">Choose target</option>
            {targets.map((item) => (
              <option key={item} value={item}>
                {item}
              </option>
            ))}
          </Select>
          <Input label="Proposed value" type="number" value={value} onChange={(e) => setValue(e.target.value)} />
        </div>
        {formError && <div className="improvement-error">{formError}</div>}
        <Button variant="primary" size="sm" disabled={busy || !allowed} onClick={() => void submit()}>
          {busy ? "Creating…" : "Create proposal"}
        </Button>
      </div>

      {(actionError || (status && !allowed)) && (
        <div className="improvement-error">
          {actionError ?? "Enable Background or Autonomous mode, the improvement capability, and local improvement consent."}
        </div>
      )}

      <div className="improvement-list">
        {proposals.length === 0 ? (
          <p className="improvement-empty">No improvement proposals yet.</p>
        ) : (
          proposals.map((proposal) => (
            <div key={proposal.id} className="improvement-item">
              <div className="improvement-item-main">
                <div className="improvement-item-title">
                  {proposal.title}
                  <Badge tone={proposalTone(proposal.status)}>{proposalStatusLabel(proposal.status)}</Badge>
                </div>
                <div className="settings-row-desc">{proposalSummary(proposal)}</div>
                <div className="improvement-rationale">{proposal.rationale}</div>
              </div>
              <div className="improvement-item-actions">{proposalActions(proposal)}</div>
            </div>
          ))
        )}
      </div>
    </section>
  );
}
