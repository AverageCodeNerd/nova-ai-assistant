import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import {
  getAutomationStatus,
  pauseAllActivity,
  resumeAllActivity,
  setAutomationCapability,
  setAutomationCapabilities,
  setAutomationMode,
} from "@/services/agentService";
import { useAgent } from "@/state/AgentContext";
import {
  isAutomationEventKind,
  mapAutomationWire,
  type AutomationView,
  type CapabilityKey,
  type CapabilityMap,
  type OperatingMode,
} from "@/types/automation";

interface AutomationContextValue {
  status: AutomationView | null;
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  setMode: (mode: OperatingMode) => Promise<void>;
  setCapabilities: (capabilities: CapabilityMap) => Promise<void>;
  setCapability: (capability: CapabilityKey, enabled: boolean) => Promise<void>;
  pause: () => Promise<void>;
  resume: () => Promise<void>;
}

const AutomationContext = createContext<AutomationContextValue | null>(null);

export function AutomationProvider({ children }: { children: React.ReactNode }) {
  const { lastEvent } = useAgent();
  const [status, setStatus] = useState<AutomationView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const apply = useCallback((wire: Awaited<ReturnType<typeof getAutomationStatus>>) => {
    if (wire) setStatus(mapAutomationWire(wire));
  }, []);

  const refresh = useCallback(async () => {
    setLoading(true);
    const wire = await getAutomationStatus();
    apply(wire);
    setError(wire ? null : "Automation settings unavailable");
    setLoading(false);
  }, [apply]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    if (lastEvent && isAutomationEventKind(lastEvent.kind)) void refresh();
  }, [lastEvent, refresh]);

  const mutate = useCallback(
    async (action: () => Promise<Awaited<ReturnType<typeof getAutomationStatus>>>) => {
      const wire = await action();
      apply(wire);
      if (!wire) await refresh();
    },
    [apply, refresh]
  );

  const value: AutomationContextValue = {
    status,
    loading,
    error,
    refresh,
    setMode: (mode) => mutate(() => setAutomationMode(mode)),
    setCapabilities: (capabilities) => mutate(() => setAutomationCapabilities(capabilities)),
    setCapability: (capability, enabled) =>
      mutate(() => setAutomationCapability(capability, enabled)),
    pause: () => mutate(() => pauseAllActivity()),
    resume: () => mutate(() => resumeAllActivity()),
  };

  return <AutomationContext.Provider value={value}>{children}</AutomationContext.Provider>;
}

export function useAutomation(): AutomationContextValue {
  const value = useContext(AutomationContext);
  if (!value) throw new Error("useAutomation must be used inside AutomationProvider");
  return value;
}
