import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import {
  createMonitorRule,
  deleteMonitorRule,
  getMonitorStatus,
  listMonitorRules,
  listMonitorTriggers,
  scanMonitors,
  setMonitorRuleEnabled,
  updateMonitorRule,
  type CreateMonitorPayload,
  type UpdateMonitorPayload,
} from "@/services/agentService";
import { useAgent } from "@/state/AgentContext";
import {
  isMonitorEventKind,
  type MonitorRuleWire,
  type MonitorStatusWire,
  type MonitorTriggerWire,
} from "@/types/monitors";

interface MonitorContextValue {
  status: MonitorStatusWire | null;
  rules: MonitorRuleWire[];
  triggers: MonitorTriggerWire[];
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  create: (payload: CreateMonitorPayload) => Promise<void>;
  update: (id: string, payload: UpdateMonitorPayload) => Promise<void>;
  remove: (id: string) => Promise<void>;
  setEnabled: (id: string, enabled: boolean) => Promise<void>;
  scan: () => Promise<MonitorTriggerWire[]>;
}

const MonitorContext = createContext<MonitorContextValue | null>(null);

export function MonitorProvider({ children }: { children: React.ReactNode }) {
  const { lastEvent } = useAgent();
  const [status, setStatus] = useState<MonitorStatusWire | null>(null);
  const [rules, setRules] = useState<MonitorRuleWire[]>([]);
  const [triggers, setTriggers] = useState<MonitorTriggerWire[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    const [nextStatus, nextRules, nextTriggers] = await Promise.all([
      getMonitorStatus(),
      listMonitorRules(),
      listMonitorTriggers(undefined, 100),
    ]);
    setStatus(nextStatus);
    setRules(nextRules ?? []);
    setTriggers(nextTriggers ?? []);
    setError(nextStatus ? null : "Event monitor unavailable");
    setLoading(false);
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    if (lastEvent && isMonitorEventKind(lastEvent.kind)) void refresh();
  }, [lastEvent, refresh]);

  const mutate = useCallback(
    async (action: () => Promise<unknown>) => {
      try {
        await action();
        await refresh();
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : "Monitor request failed");
        await refresh();
        throw caught;
      }
    },
    [refresh]
  );

  const value: MonitorContextValue = {
    status,
    rules,
    triggers,
    loading,
    error,
    refresh,
    create: (payload) => mutate(() => createMonitorRule(payload)),
    update: (id, payload) => mutate(() => updateMonitorRule(id, payload)),
    remove: (id) => mutate(() => deleteMonitorRule(id)),
    setEnabled: (id, enabled) => mutate(() => setMonitorRuleEnabled(id, enabled)),
    scan: async () => {
      const result = await scanMonitors();
      await refresh();
      return result;
    },
  };

  return <MonitorContext.Provider value={value}>{children}</MonitorContext.Provider>;
}

export function useMonitor(): MonitorContextValue {
  const value = useContext(MonitorContext);
  if (!value) throw new Error("useMonitor must be used inside MonitorProvider");
  return value;
}
