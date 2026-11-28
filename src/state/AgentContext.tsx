import React, { createContext, useContext, useEffect, useState, useRef } from "react";
import {
  checkHealth,
  connectEvents,
  suspendEvents,
  type AgentStatus,
  type AgentEvent,
} from "@/services/agentService";
import { transportRequest } from "@/services/novaTransport";

interface AgentContextValue {
  connected: boolean;
  status: AgentStatus | null;
  lastEvent: AgentEvent | null;
}

const AgentContext = createContext<AgentContextValue>({
  connected: false,
  status: null,
  lastEvent: null,
});

export function AgentProvider({ children }: { children: React.ReactNode }) {
  const [connected, setConnected] = useState(false);
  const [status, setStatus] = useState<AgentStatus | null>(null);
  const [lastEvent, setLastEvent] = useState<AgentEvent | null>(null);
  const connRef = useRef<{ close: () => void } | null>(null);

  useEffect(() => {
    let cancelled = false;

    const pollStatus = async () => {
      let healthy = false;
      try {
        healthy = await checkHealth();
      } catch {
        healthy = false;
      }
      if (cancelled) return;
      if (!healthy) {
        setConnected(false);
        setStatus(null);
        return;
      }

      try {
        const response = await transportRequest("/v1/status");
        if (cancelled) return;
        if (response.status === 200) {
          setStatus(JSON.parse(response.body) as AgentStatus);
          setConnected(true);
          return;
        }
        setStatus(null);
        setConnected(false);
        if (response.status === 401 || response.status === 403) {
          suspendEvents();
        }
      } catch {
        if (cancelled) return;
        setStatus(null);
        setConnected(false);
      }
    };

    pollStatus();
    const interval = setInterval(pollStatus, 5000);

    connRef.current = connectEvents(
      (e) => {
        if (!cancelled) setLastEvent(e);
      },
      (c) => {
        if (cancelled) return;
        if (c) void pollStatus();
        else setConnected(false);
      },
      () => {
        if (!cancelled) void pollStatus();
      }
    );

    return () => {
      cancelled = true;
      clearInterval(interval);
      connRef.current?.close();
    };
  }, []);

  return (
    <AgentContext.Provider value={{ connected, status, lastEvent }}>
      {children}
    </AgentContext.Provider>
  );
}

export function useAgent(): AgentContextValue {
  return useContext(AgentContext);
}