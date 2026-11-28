import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import {
  analyzeImprovements,
  applyImprovementProposal,
  createImprovementProposal,
  getImprovementStatus,
  getImprovementTargets,
  listImprovementMetrics,
  listImprovementProposals,
  reviewImprovementProposal,
  rollbackImprovementProposal,
} from "@/services/agentService";
import { useAgent } from "@/state/AgentContext";
import { useAutomation } from "@/state/AutomationContext";
import { usePrivacy } from "@/state/PrivacyContext";
import {
  isImprovementEventKind,
  type ImprovementMetricWire,
  type ImprovementProposalWire,
  type ImprovementStatusWire,
} from "@/types/improvement";

interface ImprovementContextValue {
  status: ImprovementStatusWire | null;
  proposals: ImprovementProposalWire[];
  metrics: ImprovementMetricWire[];
  targets: string[];
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  analyze: () => Promise<ImprovementProposalWire[]>;
  create: (payload: {
    title: string;
    rationale: string;
    target: string;
    proposed_value: number;
  }) => Promise<void>;
  review: (id: string, approved: boolean) => Promise<void>;
  apply: (id: string) => Promise<void>;
  rollback: (id: string) => Promise<void>;
}

const ImprovementContext = createContext<ImprovementContextValue | null>(null);

export function ImprovementProvider({ children }: { children: React.ReactNode }) {
  const { lastEvent, connected } = useAgent();
  const { status: automation } = useAutomation();
  const { status: privacy } = usePrivacy();
  const [status, setStatus] = useState<ImprovementStatusWire | null>(null);
  const [proposals, setProposals] = useState<ImprovementProposalWire[]>([]);
  const [metrics, setMetrics] = useState<ImprovementMetricWire[]>([]);
  const [targets, setTargets] = useState<string[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const allowed =
    connected &&
    automation?.effectiveCapabilities.improvement_analysis === true &&
    privacy?.setup_complete === true &&
    privacy.categories.some(
      (category) => category.id === "improvement_analysis" && category.effective
    );

  const refresh = useCallback(async () => {
    if (!allowed) {
      setStatus(null);
      setProposals([]);
      setMetrics([]);
      setTargets([]);
      setError(null);
      setLoading(false);
      return;
    }
    setLoading(true);
    const [nextStatus, nextProposals, nextMetrics, nextTargets] = await Promise.all([
      getImprovementStatus(),
      listImprovementProposals(100),
      listImprovementMetrics(),
      getImprovementTargets(),
    ]);
    setStatus(nextStatus);
    setProposals(nextProposals ?? []);
    setMetrics(nextMetrics ?? []);
    setTargets(nextTargets ?? []);
    setError(nextStatus ? null : "Improvement engine unavailable");
    setLoading(false);
  }, [allowed]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    if (lastEvent && isImprovementEventKind(lastEvent.kind)) void refresh();
  }, [lastEvent, refresh]);

  const mutate = useCallback(
    async (action: () => Promise<unknown>) => {
      try {
        await action();
        await refresh();
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : "Improvement request failed");
        await refresh();
        throw caught;
      }
    },
    [refresh]
  );

  const value: ImprovementContextValue = {
    status,
    proposals,
    metrics,
    targets,
    loading,
    error,
    refresh,
    analyze: async () => {
      const created = await analyzeImprovements();
      await refresh();
      return created;
    },
    create: (payload) => mutate(() => createImprovementProposal(payload)),
    review: (id, approved) => mutate(() => reviewImprovementProposal(id, approved)),
    apply: (id) => mutate(() => applyImprovementProposal(id)),
    rollback: (id) => mutate(() => rollbackImprovementProposal(id)),
  };

  return <ImprovementContext.Provider value={value}>{children}</ImprovementContext.Provider>;
}

export function useImprovement(): ImprovementContextValue {
  const value = useContext(ImprovementContext);
  if (!value) throw new Error("useImprovement must be used inside ImprovementProvider");
  return value;
}
