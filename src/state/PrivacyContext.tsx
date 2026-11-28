import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import {
  completePrivacySetup,
  getPrivacyStatus,
  setConsent,
  withdrawAllConsent,
} from "@/services/agentService";
import { useAgent } from "@/state/AgentContext";
import {
  isPrivacyEventKind,
  type ConsentChoicesPayload,
  type PrivacyStatusWire,
} from "@/types/privacy";

interface PrivacyContextValue {
  status: PrivacyStatusWire | null;
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  setup: (choices: ConsentChoicesPayload) => Promise<void>;
  set: (category: string, enabled: boolean) => Promise<void>;
  withdrawAll: () => Promise<void>;
}

const PrivacyContext = createContext<PrivacyContextValue | null>(null);

export function PrivacyProvider({ children }: { children: React.ReactNode }) {
  const { lastEvent, connected } = useAgent();
  const [status, setStatus] = useState<PrivacyStatusWire | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    const wire = await getPrivacyStatus();
    setStatus(wire);
    setError(wire ? null : "Privacy settings unavailable");
    setLoading(false);
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh, connected]);

  useEffect(() => {
    if (lastEvent && isPrivacyEventKind(lastEvent.kind)) void refresh();
  }, [lastEvent, refresh]);

  const mutate = useCallback(
    async (action: () => Promise<PrivacyStatusWire>) => {
      try {
        setStatus(await action());
        setError(null);
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : "Privacy request failed");
        await refresh();
        throw caught;
      }
    },
    [refresh]
  );

  const value: PrivacyContextValue = {
    status,
    loading,
    error,
    refresh,
    setup: (choices) => mutate(() => completePrivacySetup(choices)),
    set: (category, enabled) => mutate(() => setConsent(category, enabled)),
    withdrawAll: () => mutate(() => withdrawAllConsent()),
  };

  return <PrivacyContext.Provider value={value}>{children}</PrivacyContext.Provider>;
}

export function usePrivacy(): PrivacyContextValue {
  const value = useContext(PrivacyContext);
  if (!value) throw new Error("usePrivacy must be used inside PrivacyProvider");
  return value;
}
