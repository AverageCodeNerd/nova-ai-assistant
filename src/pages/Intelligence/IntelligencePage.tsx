import { useState } from "react";
import { Badge } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { EmptyState } from "@/components/ui/EmptyState";
import { Input } from "@/components/ui/Input";
import { Select } from "@/components/ui/Select";
import { Textarea } from "@/components/ui/Textarea";
import { Toggle } from "@/components/ui/Toggle";
import { useAgent } from "@/state/AgentContext";
import { useIntelligence } from "@/state/IntelligenceContext";
import {
  DELEGATION_ROLES,
  EXPERIENCE_KINDS,
  ROUTING_TASK_KINDS,
  decisionKindLabel,
  decisionStatusLabel,
  delegationStatusLabel,
  evidenceKindLabel,
  experienceKindLabel,
  formatIntelligenceTimestamp,
  routingTaskKindLabel,
  verificationOutcomeLabel,
  verificationStageLabel,
  type ContextAssembly,
  type ContextItem,
  type ContextSource,
  type DecisionRequest,
  type Delegation,
  type DelegationStatus,
  type ExperienceKind,
  type FactorScores,
  type FeedbackResponse,
  type PlanAssessment,
  type ResolveDecisionRequest,
} from "@/types/intelligence";
import "./IntelligencePage.css";

type Tone = "neutral" | "accent" | "warning" | "error" | "success";

function toLines(value: string): string[] {
  return value
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

function toList(value: string): string[] {
  return value
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
}

function emptyScores(): FactorScores {
  return {
    alignment: 0,
    feasibility: 0,
    information: 0,
    outcome: 0,
    cost: 0,
    time: 0,
    risk: 0,
    reversibility: 0,
    preference: 0,
    permissions: 0,
  };
}

function scoreTotal(scores: FactorScores): number {
  return Object.values(scores).reduce((sum, value) => sum + value, 0);
}

function decisionTone(kind: DecisionRequest["kind"]): Tone {
  if (kind === "blocked") return "error";
  if (kind === "needs_user_choice" || kind === "needs_information") return "warning";
  if (kind === "decided") return "success";
  return "neutral";
}

function delegationTone(status: DelegationStatus): Tone {
  if (status === "running") return "accent";
  if (status === "completed") return "success";
  if (status === "failed") return "error";
  if (status === "cancelled") return "warning";
  return "neutral";
}

function parseContextItems(value: string): ContextItem[] {
  return toLines(value).map((line, index) => {
    const parts = line.split("|").map((part) => part.trim());
    if (!parts[1]) {
      return { id: `item-${index + 1}`, content: line, source: "objective" };
    }
    const source = (parts[2] || "objective") as ContextSource;
    return { id: parts[0] || `item-${index + 1}`, content: parts[1], source };
  });
}

function Field({ label, value, mono = false }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="int-field">
      <span className="int-field-label">{label}</span>
      <span className={`int-field-value ${mono ? "mono" : ""}`}>{value || "—"}</span>
    </div>
  );
}

function DecisionCard({
  decision,
  disabled,
  onResolve,
}: {
  decision: DecisionRequest;
  disabled: boolean;
  onResolve: (id: string, input: ResolveDecisionRequest) => Promise<unknown>;
}) {
  const [choiceId, setChoiceId] = useState<string | null>(null);
  const [freeText, setFreeText] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [localError, setLocalError] = useState<string | null>(null);

  const submit = async () => {
    const text = freeText.trim();
    if (!choiceId && !text) {
      setLocalError("Choose an option or provide the information NOVA is missing.");
      return;
    }
    setBusy(true);
    setLocalError(null);
    try {
      await onResolve(decision.id, {
        choice_id: choiceId ?? undefined,
        free_text: text || undefined,
        note: note.trim() || undefined,
      });
      setChoiceId(null);
      setFreeText("");
      setNote("");
    } catch (caught) {
      setLocalError(caught instanceof Error ? caught.message : "Could not resolve decision");
    } finally {
      setBusy(false);
    }
  };

  return (
    <article className="int-card">
      <div className="int-card-top">
        <span className="int-eyebrow">{decisionKindLabel(decision.kind)}</span>
        <Badge tone={decisionTone(decision.kind)}>{decisionStatusLabel(decision.status)}</Badge>
        <span className="int-time mono">{formatIntelligenceTimestamp(decision.created_at)}</span>
      </div>
      <h3 className="int-card-title">{decision.question}</h3>

      {decision.context.length > 0 && (
        <div className="int-context">
          <span className="int-field-label">Context</span>
          {decision.context.map((item, index) => (
            <p key={`${decision.id}-context-${index}`} className="int-paragraph">{item}</p>
          ))}
        </div>
      )}

      {decision.recommendation && (
        <div className="int-callout">
          <span className="int-field-label">Recommendation</span>
          <span>{decision.recommendation}</span>
        </div>
      )}
      {decision.why_user_input_required && (
        <div className="int-callout int-callout-warning">
          <span className="int-field-label">Why your input is required</span>
          <span>{decision.why_user_input_required}</span>
        </div>
      )}
      {decision.after_choice && (
        <div className="int-callout">
          <span className="int-field-label">What happens next</span>
          <span>{decision.after_choice}</span>
        </div>
      )}
      {decision.evaluation.rationale && (
        <div className="int-paragraph int-muted">{decision.evaluation.rationale}</div>
      )}
      {decision.evaluation.warnings.map((warning, index) => (
        <div key={`${decision.id}-warning-${index}`} className="int-warning">{warning}</div>
      ))}

      {decision.alternatives.length > 0 && (
        <div className="int-alternatives">
          <span className="int-field-label">Options</span>
          {decision.alternatives.map((alternative) => (
            <div
              key={alternative.id}
              className={`int-alternative ${choiceId === alternative.id ? "int-alternative-selected" : ""}`}
            >
              <button
                type="button"
                className="int-option"
                aria-pressed={choiceId === alternative.id}
                disabled={disabled || busy}
                onClick={() => setChoiceId(alternative.id)}
              >
                <span>{alternative.title}</span>
                <span className="int-option-score mono">{scoreTotal(alternative.scores) >= 0 ? "+" : ""}{scoreTotal(alternative.scores)}</span>
              </button>
              {alternative.summary && <p className="int-paragraph int-muted">{alternative.summary}</p>}
              {alternative.advantages.length > 0 && (
                <p className="int-paragraph"><span className="int-positive">Advantages:</span> {alternative.advantages.join(" · ")}</p>
              )}
              {alternative.disadvantages.length > 0 && (
                <p className="int-paragraph"><span className="int-negative">Disadvantages:</span> {alternative.disadvantages.join(" · ")}</p>
              )}
              {alternative.evidence.map((item, index) => (
                <div key={`${alternative.id}-evidence-${index}`} className="int-evidence">
                  <Badge tone={item.verified ? "success" : "neutral"}>{evidenceKindLabel(item.kind)}</Badge>
                  <span>{item.text}</span>
                  {item.source_reference && <span className="int-muted mono">{item.source_reference}</span>}
                </div>
              ))}
            </div>
          ))}
        </div>
      )}

      <Textarea
        label="Free-text answer"
        value={freeText}
        rows={2}
        disabled={disabled || busy}
        placeholder="Provide the choice or missing information…"
        onChange={(event) => setFreeText(event.target.value)}
      />
      <Input
        label="Note (optional)"
        value={note}
        disabled={disabled || busy}
        placeholder="Why this answer"
        onChange={(event) => setNote(event.target.value)}
      />
      {localError && <div className="int-error">{localError}</div>}
      <Button variant="primary" size="sm" disabled={disabled || busy} onClick={() => void submit()}>
        {busy ? "Submitting…" : "Submit decision"}
      </Button>
    </article>
  );
}

function DelegationCard({ delegation }: { delegation: Delegation }) {
  const limits = delegation.limits;
  return (
    <article className="int-card">
      <div className="int-card-top">
        <span className="int-eyebrow">{delegation.role}</span>
        <Badge tone={delegationTone(delegation.status)}>{delegationStatusLabel(delegation.status)}</Badge>
        <span className="int-time mono">{formatIntelligenceTimestamp(delegation.created_at)}</span>
      </div>
      <h3 className="int-card-title">{delegation.objective}</h3>
      <div className="int-fields">
        <Field label="Scope" value={delegation.scope} />
        <Field label="Assigned task" value={delegation.assigned_task_id ?? ""} mono />
        <Field label="Depth" value={String(delegation.depth)} />
        <Field label="Coordinator" value={delegation.coordinator_task_id ?? ""} mono />
        <Field label="Parent" value={delegation.parent_delegation_id ?? ""} mono />
        <Field label="Permissions" value={delegation.inherited_permissions.join(", ")} />
        <Field
          label="Limits"
          value={`${limits.max_concurrent} concurrent · depth ${limits.max_depth} · ${limits.max_duration_ms} ms · ${limits.max_model_calls} calls`}
        />
      </div>
      {delegation.context.length > 0 && (
        <p className="int-paragraph int-muted">Context: {delegation.context.join(" · ")}</p>
      )}
      {delegation.error && <div className="int-warning">{delegation.error}</div>}
      {delegation.result && (
        <div className="int-callout">
          <span className="int-field-label">Result · {delegation.result.outcome || "completed"}</span>
          <span>{delegation.result.summary}</span>
          {delegation.result.evidence.length > 0 && (
            <span className="int-muted">{delegation.result.evidence.join(" · ")}</span>
          )}
        </div>
      )}
    </article>
  );
}

export function IntelligencePage() {
  const { connected } = useAgent();
  const {
    status,
    config,
    decisions,
    delegations,
    routes,
    verifications,
    experience,
    preferences,
    loading,
    error,
    refresh,
    createDecision,
    resolveDecision,
    delegate,
    refreshAgents,
    validatePlan,
    recordFeedback,
    assembleContext,
  } = useIntelligence();

  const [question, setQuestion] = useState("");
  const [decisionContext, setDecisionContext] = useState("");
  const [alternativesText, setAlternativesText] = useState("");
  const [decisionError, setDecisionError] = useState<string | null>(null);
  const [decisionBusy, setDecisionBusy] = useState(false);

  const [role, setRole] = useState(DELEGATION_ROLES[0]);
  const [objective, setObjective] = useState("");
  const [scope, setScope] = useState("");
  const [agentContext, setAgentContext] = useState("");
  const [permissions, setPermissions] = useState("");
  const [parentId, setParentId] = useState("");
  const [delegateError, setDelegateError] = useState<string | null>(null);
  const [delegateBusy, setDelegateBusy] = useState(false);

  const [planJson, setPlanJson] = useState("");
  const [planPermissions, setPlanPermissions] = useState("");
  const [assessment, setAssessment] = useState<PlanAssessment | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [planBusy, setPlanBusy] = useState(false);

  const [feedbackKind, setFeedbackKind] = useState<ExperienceKind>(EXPERIENCE_KINDS[0]);
  const [feedbackSubject, setFeedbackSubject] = useState("");
  const [feedbackOutcome, setFeedbackOutcome] = useState("");
  const [feedbackLesson, setFeedbackLesson] = useState("");
  const [feedbackSource, setFeedbackSource] = useState("");
  const [proposeMemory, setProposeMemory] = useState(false);
  const [feedbackResult, setFeedbackResult] = useState<FeedbackResponse | null>(null);
  const [feedbackError, setFeedbackError] = useState<string | null>(null);
  const [feedbackBusy, setFeedbackBusy] = useState(false);

  const [contextObjective, setContextObjective] = useState("");
  const [contextBudget, setContextBudget] = useState("8192");
  const [contextItems, setContextItems] = useState("");
  const [assembly, setAssembly] = useState<ContextAssembly | null>(null);
  const [contextError, setContextError] = useState<string | null>(null);
  const [contextBusy, setContextBusy] = useState(false);

  const activeDelegations = delegations.filter((item) => item.status === "queued" || item.status === "running");
  const completedDelegations = delegations.filter((item) => item.status === "completed");
  const failedDelegations = delegations.filter((item) => item.status === "failed" || item.status === "cancelled");
  const latestRoute = routes[0] ?? null;

  const submitDecision = async () => {
    if (question.trim().length < 3) {
      setDecisionError("Describe the question in at least three characters.");
      return;
    }
    setDecisionBusy(true);
    setDecisionError(null);
    try {
      const parsed = toLines(alternativesText).map((line, index) => ({
        id: `a${index + 1}`,
        title: line.split("|")[0].trim() || `Option ${index + 1}`,
        summary: line.includes("|") ? line.slice(line.indexOf("|") + 1).trim() : "",
        advantages: [],
        disadvantages: [],
        scores: emptyScores(),
        evidence: [],
      }));
      await createDecision({
        question: question.trim(),
        context: toLines(decisionContext),
        alternatives: parsed,
      });
      setQuestion("");
      setDecisionContext("");
      setAlternativesText("");
    } catch (caught) {
      setDecisionError(caught instanceof Error ? caught.message : "Could not create decision request");
    } finally {
      setDecisionBusy(false);
    }
  };

  const submitDelegation = async () => {
    if (objective.trim().length < 3) {
      setDelegateError("Describe the delegation objective in at least three characters.");
      return;
    }
    setDelegateBusy(true);
    setDelegateError(null);
    try {
      await delegate({
        role: role.trim() || "researcher",
        objective: objective.trim(),
        scope: scope.trim(),
        context: toLines(agentContext),
        requested_permissions: toList(permissions),
        parent_delegation_id: parentId.trim() || null,
      });
      setObjective("");
      setScope("");
      setAgentContext("");
      setPermissions("");
      setParentId("");
    } catch (caught) {
      setDelegateError(caught instanceof Error ? caught.message : "Could not delegate role");
    } finally {
      setDelegateBusy(false);
    }
  };

  const submitPlan = async () => {
    if (!planJson.trim()) {
      setPlanError("Paste a plan as JSON before validating it.");
      return;
    }
    setPlanBusy(true);
    setPlanError(null);
    setAssessment(null);
    try {
      setAssessment(await validatePlan({ plan_json: planJson, available_permissions: toList(planPermissions) }));
    } catch (caught) {
      setPlanError(caught instanceof Error ? caught.message : "Could not validate plan");
    } finally {
      setPlanBusy(false);
    }
  };

  const submitFeedback = async () => {
    if (feedbackSubject.trim().length < 3 || feedbackLesson.trim().length < 3) {
      setFeedbackError("Subject and lesson must each be at least three characters.");
      return;
    }
    setFeedbackBusy(true);
    setFeedbackError(null);
    setFeedbackResult(null);
    try {
      setFeedbackResult(
        await recordFeedback({
          kind: feedbackKind,
          subject: feedbackSubject.trim(),
          outcome: feedbackOutcome.trim(),
          lesson: feedbackLesson.trim(),
          source_reference: feedbackSource.trim() || null,
          propose_memory: proposeMemory,
        })
      );
      setFeedbackSubject("");
      setFeedbackOutcome("");
      setFeedbackLesson("");
      setFeedbackSource("");
      setProposeMemory(false);
    } catch (caught) {
      setFeedbackError(caught instanceof Error ? caught.message : "Could not record feedback");
    } finally {
      setFeedbackBusy(false);
    }
  };

  const submitContext = async () => {
    const budget = Number(contextBudget);
    if (!contextObjective.trim() || !Number.isInteger(budget) || budget < 1) {
      setContextError("Provide an objective and a positive whole-number token budget.");
      return;
    }
    setContextBusy(true);
    setContextError(null);
    setAssembly(null);
    try {
      setAssembly(
        await assembleContext({
          objective: contextObjective.trim(),
          budget_tokens: budget,
          items: parseContextItems(contextItems),
        })
      );
    } catch (caught) {
      setContextError(caught instanceof Error ? caught.message : "Could not assemble context");
    } finally {
      setContextBusy(false);
    }
  };

  return (
    <div className="intelligence-page">
      <div className="intelligence-topbar">
        <div>
          <div className="intelligence-title">Intelligence core</div>
          <div className="intelligence-subtitle">
            Local routing · decisions · delegation · verification · learning
          </div>
        </div>
        <div className="intelligence-topbar-actions">
          <Badge tone={connected && status?.provider_available ? "success" : "warning"}>
            {!connected
              ? "Agent unavailable"
              : status?.provider_available
                ? "Provider online"
                : status?.provider_error
                  ? "Provider blocked"
                  : "Provider checking"}
          </Badge>
          <Button variant="secondary" size="sm" disabled={!connected || loading} onClick={() => void refresh()}>
            Refresh
          </Button>
        </div>
      </div>
      {status?.provider_error && <div className="intelligence-error mono">{status.provider_error}</div>}
      {error && <div className="intelligence-error">{error}</div>}

      <div className="intelligence-columns">
        <section className="intelligence-column">
          <div className="intelligence-column-title">
            <span>Outstanding decisions</span>
            <Badge tone={status?.decisions.outstanding ? "warning" : "neutral"}>
              {status?.decisions.outstanding ?? decisions.length}
            </Badge>
          </div>
          <div className="intelligence-column-body">
            {status && (
              <div className="int-summary">
                <span>{status.decisions.total} total</span>
                <span>{status.decisions.needs_user_choice} need choice</span>
                <span>{status.decisions.needs_information} need information</span>
                <span>{status.decisions.blocked} blocked</span>
              </div>
            )}
            {decisions.length === 0 ? (
              <EmptyState
                title="No outstanding decisions"
                description="NOVA will surface choices, missing information, and blocked actions here."
              />
            ) : (
              decisions.map((decision) => (
                <DecisionCard
                  key={decision.id}
                  decision={decision}
                  disabled={!connected}
                  onResolve={resolveDecision}
                />
              ))
            )}

            <form className="int-form" onSubmit={(event) => { event.preventDefault(); void submitDecision(); }}>
              <div className="int-form-title">Create decision request</div>
              <Textarea
                label="Question"
                value={question}
                rows={2}
                disabled={!connected || decisionBusy}
                placeholder="What decision needs to be recorded?"
                onChange={(event) => setQuestion(event.target.value)}
              />
              <Textarea
                label="Context (one item per line)"
                value={decisionContext}
                rows={2}
                disabled={!connected || decisionBusy}
                onChange={(event) => setDecisionContext(event.target.value)}
              />
              <Textarea
                label="Alternatives (one per line: title | summary)"
                value={alternativesText}
                rows={2}
                disabled={!connected || decisionBusy}
                onChange={(event) => setAlternativesText(event.target.value)}
              />
              {decisionError && <div className="int-error">{decisionError}</div>}
              <Button variant="primary" size="sm" type="submit" disabled={!connected || decisionBusy}>
                {decisionBusy ? "Creating…" : "Create decision"}
              </Button>
            </form>
          </div>
        </section>

        <section className="intelligence-column">
          <div className="intelligence-column-title">
            <span>Agent activity</span>
            <Badge tone={status?.delegations.active ? "accent" : "neutral"}>
              {status?.delegations.active ?? activeDelegations.length} active
            </Badge>
          </div>
          <div className="intelligence-column-body">
            {status && (
              <div className="int-summary">
                <span>{status.delegations.total} total</span>
                <span>{status.delegations.completed} completed</span>
                <span>{status.delegations.failed} failed</span>
              </div>
            )}
            <div className="int-actions">
              <Button variant="secondary" size="sm" disabled={!connected} onClick={() => void refreshAgents()}>
                Refresh agent states
              </Button>
            </div>

            {[
              { label: "Active", items: activeDelegations },
              { label: "Completed", items: completedDelegations },
              { label: "Failed or cancelled", items: failedDelegations },
            ].map((group) => (
              <div key={group.label} className="int-group">
                <div className="int-group-title">{group.label}</div>
                {group.items.length === 0 ? (
                  <div className="int-empty-line">No {group.label.toLowerCase()} delegations.</div>
                ) : (
                  group.items.map((delegation) => <DelegationCard key={delegation.id} delegation={delegation} />)
                )}
              </div>
            ))}

            <form className="int-form" onSubmit={(event) => { event.preventDefault(); void submitDelegation(); }}>
              <div className="int-form-title">Delegate a role</div>
              <Select label="Role" value={role} disabled={!connected || delegateBusy} onChange={(event) => setRole(event.target.value)}>
                {DELEGATION_ROLES.map((item) => <option key={item} value={item}>{item}</option>)}
              </Select>
              <Textarea
                label="Objective"
                value={objective}
                rows={2}
                disabled={!connected || delegateBusy}
                placeholder="Minimal, bounded assignment"
                onChange={(event) => setObjective(event.target.value)}
              />
              <Input label="Scope" value={scope} disabled={!connected || delegateBusy} onChange={(event) => setScope(event.target.value)} />
              <Textarea
                label="Context (one item per line)"
                value={agentContext}
                rows={2}
                disabled={!connected || delegateBusy}
                onChange={(event) => setAgentContext(event.target.value)}
              />
              <Input
                label="Requested permissions (comma separated)"
                value={permissions}
                disabled={!connected || delegateBusy}
                onChange={(event) => setPermissions(event.target.value)}
              />
              <Input
                label="Parent delegation id (optional)"
                value={parentId}
                disabled={!connected || delegateBusy}
                onChange={(event) => setParentId(event.target.value)}
              />
              {delegateError && <div className="int-error">{delegateError}</div>}
              <Button variant="primary" size="sm" type="submit" disabled={!connected || delegateBusy}>
                {delegateBusy ? "Delegating…" : "Delegate role"}
              </Button>
            </form>
          </div>
        </section>

        <section className="intelligence-column">
          <div className="intelligence-column-title">
            <span>Diagnostics</span>
            <Badge tone={verifications.length ? "accent" : "neutral"}>{verifications.length} checks</Badge>
          </div>
          <div className="intelligence-column-body">
            {status && (
              <div className="int-summary">
                <span>{status.route_decisions} routes</span>
                <span>{status.context_assemblies} assemblies</span>
                <span>{status.verification_records} verifications</span>
                <span>{status.experience_records} lessons</span>
              </div>
            )}

            <div className="int-group">
              <div className="int-group-title">Model routing</div>
              {latestRoute ? (
                <div className="int-card">
                  <div className="int-card-top">
                    <span className="int-eyebrow">{routingTaskKindLabel(latestRoute.task_kind)}</span>
                    <Badge tone={latestRoute.fallback_used ? "warning" : "success"}>
                      {latestRoute.fallback_used ? "Fallback" : "Selected"}
                    </Badge>
                    <span className="int-time mono">{formatIntelligenceTimestamp(latestRoute.created_at)}</span>
                  </div>
                  <div className="int-card-title mono">{latestRoute.selected_model ?? "No model available"}</div>
                  <p className="int-paragraph int-muted">{latestRoute.reason}</p>
                  <div className="int-fields">
                    <Field label="Requested tokens" value={String(latestRoute.requested_context_tokens)} />
                    <Field label="Available memory" value={latestRoute.available_memory_mb ? `${latestRoute.available_memory_mb} MB` : ""} />
                    <Field label="Default model" value={preferences?.default_model ?? config?.default_model ?? ""} mono />
                  </div>
                  {latestRoute.warnings.map((warning, index) => (
                    <div key={`route-warning-${index}`} className="int-warning">{warning}</div>
                  ))}
                  {latestRoute.candidates.map((candidate) => (
                    <div key={candidate.name} className="int-candidate">
                      <div className="int-candidate-top">
                        <span className="mono">{candidate.name}</span>
                        <span className="int-option-score mono">{candidate.score >= 0 ? "+" : ""}{candidate.score}</span>
                      </div>
                      <div className="int-muted">{candidate.reason}</div>
                      {candidate.context_window_estimate ? (
                        <div className="int-muted mono">~{candidate.context_window_estimate} tokens</div>
                      ) : null}
                      {(candidate.warnings ?? []).map((warning, index) => (
                        <div key={`${candidate.name}-warning-${index}`} className="int-warning">{warning}</div>
                      ))}
                    </div>
                  ))}
                  {Object.entries(preferences?.preferred_models ?? {}).length > 0 && (
                    <div className="int-preferences">
                      <span className="int-field-label">Preferred models</span>
                      {Object.entries(preferences?.preferred_models ?? {}).map(([kind, model]) => (
                        <div key={kind} className="int-preference-row">
                          <span>{routingTaskKindLabel(kind as (typeof ROUTING_TASK_KINDS)[number])}</span>
                          <span className="mono">{model}</span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              ) : (
                <div className="int-empty-line">No routing decisions recorded yet.</div>
              )}
            </div>

            <div className="int-group">
              <div className="int-group-title">Context assembly</div>
              <div className="int-summary">
                <span>Budget {config?.context_budget_tokens ?? "—"} tokens</span>
                <span>Reserve {config?.context_reserve_tokens ?? "—"} tokens</span>
              </div>
              {assembly ? (
                <div className="int-card">
                  <div className="int-card-top">
                    <span className="int-eyebrow">Assembly {assembly.estimated_tokens}/{assembly.budget_tokens} tokens</span>
                    <span className="int-time mono">{formatIntelligenceTimestamp(assembly.created_at)}</span>
                  </div>
                  <Field label="Included" value={`${assembly.included.length} items`} />
                  <Field label="Omitted" value={`${assembly.omitted.length} items`} />
                  {assembly.warnings.map((warning, index) => (
                    <div key={`assembly-warning-${index}`} className="int-warning">{warning}</div>
                  ))}
                </div>
              ) : (
                <div className="int-empty-line">No context assembly run this session.</div>
              )}
              <form className="int-form" onSubmit={(event) => { event.preventDefault(); void submitContext(); }}>
                <Textarea
                  label="Objective"
                  value={contextObjective}
                  rows={2}
                  disabled={!connected || contextBusy}
                  onChange={(event) => setContextObjective(event.target.value)}
                />
                <Input
                  label="Budget tokens"
                  type="number"
                  value={contextBudget}
                  disabled={!connected || contextBusy}
                  onChange={(event) => setContextBudget(event.target.value)}
                />
                <Textarea
                  label="Items (one per line: id | content | source)"
                  value={contextItems}
                  rows={2}
                  disabled={!connected || contextBusy}
                  onChange={(event) => setContextItems(event.target.value)}
                />
                {contextError && <div className="int-error">{contextError}</div>}
                <Button variant="secondary" size="sm" type="submit" disabled={!connected || contextBusy}>
                  {contextBusy ? "Assembling…" : "Assemble context"}
                </Button>
              </form>
            </div>

            <div className="int-group">
              <div className="int-group-title">Verification</div>
              {verifications.length === 0 ? (
                <div className="int-empty-line">No verification records yet.</div>
              ) : (
                verifications.slice(0, 20).map((record) => (
                  <div key={record.id} className="int-card">
                    <div className="int-card-top">
                      <span className="int-eyebrow">{verificationStageLabel(record.stage)}</span>
                      <Badge tone={record.outcome === "action_failed" || record.outcome === "result_not_verified" ? "error" : "success"}>
                        {verificationOutcomeLabel(record.outcome)}
                      </Badge>
                      <span className="int-time mono">{formatIntelligenceTimestamp(record.created_at)}</span>
                    </div>
                    <div className="int-muted">{record.summary}</div>
                    {record.evidence.map((item, index) => (
                      <div key={`${record.id}-evidence-${index}`} className="int-paragraph int-muted">{item}</div>
                    ))}
                    {record.retry_recommended && <div className="int-warning">Replanning recommended</div>}
                    {record.limits_exhausted && <div className="int-warning">Retry limits exhausted</div>}
                  </div>
                ))
              )}
              <form className="int-form" onSubmit={(event) => { event.preventDefault(); void submitPlan(); }}>
                <div className="int-form-title">Validate plan JSON</div>
                <Textarea
                  label="Plan JSON"
                  value={planJson}
                  rows={3}
                  disabled={!connected || planBusy}
                  placeholder='{"steps":[...]}'
                  onChange={(event) => setPlanJson(event.target.value)}
                />
                <Input
                  label="Available permissions (comma separated)"
                  value={planPermissions}
                  disabled={!connected || planBusy}
                  onChange={(event) => setPlanPermissions(event.target.value)}
                />
                {planError && <div className="int-error">{planError}</div>}
                <Button variant="secondary" size="sm" type="submit" disabled={!connected || planBusy}>
                  {planBusy ? "Validating…" : "Validate plan"}
                </Button>
              </form>
              {assessment && (
                <div className="int-card">
                  <div className="int-card-top">
                    <span className="int-eyebrow">Plan assessment</span>
                    <Badge tone={assessment.valid ? "success" : "error"}>
                      {assessment.valid ? "Valid" : "Invalid"}
                    </Badge>
                  </div>
                  <Field label="Steps" value={String(assessment.step_count)} />
                  {[...assessment.issues, ...assessment.missing_permissions, ...assessment.prerequisites, ...assessment.warnings].map((item, index) => (
                    <div key={`assessment-${index}`} className="int-paragraph int-muted">{item}</div>
                  ))}
                </div>
              )}
            </div>

            <div className="int-group">
              <div className="int-group-title">Learning</div>
              {experience.length === 0 ? (
                <div className="int-empty-line">No recorded lessons yet.</div>
              ) : (
                experience.slice(0, 10).map((item) => (
                  <div key={item.id} className="int-card">
                    <div className="int-card-top">
                      <span className="int-eyebrow">{experienceKindLabel(item.kind)}</span>
                      <span className="int-time mono">{formatIntelligenceTimestamp(item.updated_at)}</span>
                    </div>
                    <div className="int-card-title">{item.subject}</div>
                    <div className="int-muted">{item.outcome}</div>
                    <div className="int-paragraph">{item.lesson}</div>
                  </div>
                ))
              )}
              <form className="int-form" onSubmit={(event) => { event.preventDefault(); void submitFeedback(); }}>
                <div className="int-form-title">Record feedback</div>
                <Select
                  label="Kind"
                  value={feedbackKind}
                  disabled={!connected || feedbackBusy}
                  onChange={(event) => setFeedbackKind(event.target.value as ExperienceKind)}
                >
                  {EXPERIENCE_KINDS.map((kind) => <option key={kind} value={kind}>{experienceKindLabel(kind)}</option>)}
                </Select>
                <Input label="Subject" value={feedbackSubject} disabled={!connected || feedbackBusy} onChange={(event) => setFeedbackSubject(event.target.value)} />
                <Input label="Outcome" value={feedbackOutcome} disabled={!connected || feedbackBusy} onChange={(event) => setFeedbackOutcome(event.target.value)} />
                <Textarea label="Lesson" value={feedbackLesson} rows={2} disabled={!connected || feedbackBusy} onChange={(event) => setFeedbackLesson(event.target.value)} />
                <Input label="Source reference (optional)" value={feedbackSource} disabled={!connected || feedbackBusy} onChange={(event) => setFeedbackSource(event.target.value)} />
                <div className="int-toggle-row">
                  <span>Propose memory (requires approval)</span>
                  <Toggle checked={proposeMemory} disabled={!connected || feedbackBusy} label="Propose memory" onChange={setProposeMemory} />
                </div>
                {feedbackError && <div className="int-error">{feedbackError}</div>}
                <Button variant="primary" size="sm" type="submit" disabled={!connected || feedbackBusy}>
                  {feedbackBusy ? "Recording…" : "Record feedback"}
                </Button>
              </form>
              {feedbackResult && (
                <div className="int-callout">
                  <span className="int-field-label">Feedback recorded</span>
                  <span>{feedbackResult.record.subject}</span>
                  {feedbackResult.memory_candidate ? (
                    <span className="int-muted">Memory candidate: {feedbackResult.memory_candidate.content}</span>
                  ) : (
                    <span className="int-muted">No memory candidate proposed.</span>
                  )}
                </div>
              )}
            </div>
          </div>
        </section>
      </div>
    </div>
  );
}
