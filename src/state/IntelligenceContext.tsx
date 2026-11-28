import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import {
  assembleContext,
  createDecisionRequest,
  delegateAgent,
  getIntelligenceStatus,
  getRoutingPreferences,
  listDecisionRequests,
  listDelegations,
  listExperience,
  listModelRoutes,
  listVerifications,
  recordFeedback,
  recordVerification,
  refreshDelegations,
  resolveDecisionRequest,
  selectModel,
  updateRoutingPreferences,
  validateIntelligencePlan,
} from "@/services/agentService";
import { useAgent } from "@/state/AgentContext";
import {
  isIntelligenceEventKind,
  type ContextAssembly,
  type ContextAssemblyRequest,
  type DecisionInput,
  type DecisionRequest,
  type Delegation,
  type DelegationRequest,
  type ExperienceRecord,
  type FeedbackRequest,
  type FeedbackResponse,
  type IntelligenceConfig,
  type IntelligenceStatus,
  type ModelRoute,
  type ModelSelectionRequest,
  type PlanAssessment,
  type PlanValidationRequest,
  type RecordVerificationRequest,
  type ResolveDecisionRequest,
  type RoutingPreferences,
  type VerificationRecord,
} from "@/types/intelligence";

interface IntelligenceContextValue {
  status: IntelligenceStatus | null;
  config: IntelligenceConfig | null;
  decisions: DecisionRequest[];
  delegations: Delegation[];
  routes: ModelRoute[];
  verifications: VerificationRecord[];
  experience: ExperienceRecord[];
  preferences: RoutingPreferences | null;
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  createDecision: (input: DecisionInput) => Promise<DecisionRequest>;
  resolveDecision: (id: string, input: ResolveDecisionRequest) => Promise<DecisionRequest>;
  delegate: (input: DelegationRequest) => Promise<Delegation>;
  refreshAgents: () => Promise<Delegation[]>;
  validatePlan: (input: PlanValidationRequest) => Promise<PlanAssessment>;
  recordVerification: (input: RecordVerificationRequest) => Promise<VerificationRecord>;
  recordFeedback: (input: FeedbackRequest) => Promise<FeedbackResponse>;
  selectModel: (input: ModelSelectionRequest) => Promise<ModelRoute>;
  assembleContext: (input: ContextAssemblyRequest) => Promise<ContextAssembly>;
  updatePreferences: (preferences: RoutingPreferences) => Promise<RoutingPreferences>;
}

const IntelligenceContext = createContext<IntelligenceContextValue | null>(null);

export function IntelligenceProvider({ children }: { children: React.ReactNode }) {
  const { connected, lastEvent } = useAgent();
  const [status, setStatus] = useState<IntelligenceStatus | null>(null);
  const [config, setConfig] = useState<IntelligenceConfig | null>(null);
  const [decisions, setDecisions] = useState<DecisionRequest[]>([]);
  const [delegations, setDelegations] = useState<Delegation[]>([]);
  const [routes, setRoutes] = useState<ModelRoute[]>([]);
  const [verifications, setVerifications] = useState<VerificationRecord[]>([]);
  const [experience, setExperience] = useState<ExperienceRecord[]>([]);
  const [preferences, setPreferences] = useState<RoutingPreferences | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const clear = useCallback(() => {
    setStatus(null);
    setConfig(null);
    setDecisions([]);
    setDelegations([]);
    setRoutes([]);
    setVerifications([]);
    setExperience([]);
    setPreferences(null);
    setError(null);
    setLoading(false);
  }, []);

  const refresh = useCallback(async () => {
    if (!connected) {
      clear();
      return;
    }
    setLoading(true);
    const [nextStatus, nextDecisions, nextDelegations, nextRoutes, nextVerifications, nextExperience, nextPreferences] =
      await Promise.all([
        getIntelligenceStatus(),
        listDecisionRequests(true, 100),
        listDelegations(),
        listModelRoutes(),
        listVerifications(undefined, 100),
        listExperience(),
        getRoutingPreferences(),
      ]);
    setStatus(nextStatus);
    setConfig(nextStatus?.config ?? null);
    setDecisions(nextDecisions ?? []);
    setDelegations(nextDelegations ?? []);
    setRoutes(nextRoutes ?? []);
    setVerifications(nextVerifications ?? []);
    setExperience(nextExperience ?? []);
    setPreferences(nextPreferences);
    setError(nextStatus ? null : "Intelligence core unavailable");
    setLoading(false);
  }, [clear, connected]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    if (lastEvent && isIntelligenceEventKind(lastEvent.kind)) void refresh();
  }, [lastEvent, refresh]);

  const mutate = useCallback(
    async <T,>(action: () => Promise<T>): Promise<T> => {
      try {
        const result = await action();
        await refresh();
        return result;
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : "Intelligence request failed");
        await refresh();
        throw caught;
      }
    },
    [refresh]
  );

  const value: IntelligenceContextValue = {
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
    createDecision: (input) => mutate(() => createDecisionRequest(input)),
    resolveDecision: (id, input) => mutate(() => resolveDecisionRequest(id, input)),
    delegate: (input) => mutate(() => delegateAgent(input)),
    refreshAgents: async () => {
      const updated = await refreshDelegations();
      await refresh();
      return updated;
    },
    validatePlan: (input) => mutate(() => validateIntelligencePlan(input)),
    recordVerification: (input) => mutate(() => recordVerification(input)),
    recordFeedback: (input) => mutate(() => recordFeedback(input)),
    selectModel: (input) => mutate(() => selectModel(input)),
    assembleContext: (input) => mutate(() => assembleContext(input)),
    updatePreferences: (next) => mutate(() => updateRoutingPreferences(next)),
  };

  return <IntelligenceContext.Provider value={value}>{children}</IntelligenceContext.Provider>;
}

export function useIntelligence(): IntelligenceContextValue {
  const value = useContext(IntelligenceContext);
  if (!value) throw new Error("useIntelligence must be used inside IntelligenceProvider");
  return value;
}
