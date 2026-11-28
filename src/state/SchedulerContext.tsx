import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import {
  createSchedule,
  deleteSchedule,
  getSchedulerStatus,
  listScheduleRuns,
  listSchedules,
  runScheduleNow,
  setScheduleEnabled,
  updateSchedule,
  type CreateSchedulePayload,
  type UpdateSchedulePayload,
} from "@/services/agentService";
import { useAgent } from "@/state/AgentContext";
import {
  isSchedulerEventKind,
  type ScheduleRunWire,
  type ScheduleWire,
  type SchedulerStatusWire,
} from "@/types/scheduler";

interface SchedulerContextValue {
  status: SchedulerStatusWire | null;
  schedules: ScheduleWire[];
  runs: ScheduleRunWire[];
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  create: (payload: CreateSchedulePayload) => Promise<ScheduleWire>;
  update: (id: string, payload: UpdateSchedulePayload) => Promise<void>;
  remove: (id: string) => Promise<void>;
  setEnabled: (id: string, enabled: boolean) => Promise<void>;
  runNow: (id: string) => Promise<void>;
}

const SchedulerContext = createContext<SchedulerContextValue | null>(null);

export function SchedulerProvider({ children }: { children: React.ReactNode }) {
  const { lastEvent } = useAgent();
  const [status, setStatus] = useState<SchedulerStatusWire | null>(null);
  const [schedules, setSchedules] = useState<ScheduleWire[]>([]);
  const [runs, setRuns] = useState<ScheduleRunWire[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    const [nextStatus, nextSchedules, nextRuns] = await Promise.all([
      getSchedulerStatus(),
      listSchedules(),
      listScheduleRuns(undefined, 100),
    ]);
    setStatus(nextStatus);
    setSchedules(nextSchedules ?? []);
    setRuns(nextRuns ?? []);
    setError(nextStatus ? null : "Scheduler unavailable");
    setLoading(false);
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    if (lastEvent && isSchedulerEventKind(lastEvent.kind)) void refresh();
  }, [lastEvent, refresh]);

  const mutate = useCallback(
    async (action: () => Promise<unknown>) => {
      try {
        await action();
        await refresh();
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : "Scheduler request failed");
        await refresh();
        throw caught;
      }
    },
    [refresh]
  );

  const value: SchedulerContextValue = {
    status,
    schedules,
    runs,
    loading,
    error,
    refresh,
    create: async (payload) => {
      let created: ScheduleWire | null = null;
      await mutate(async () => {
        created = await createSchedule(payload);
      });
      if (!created) throw new Error("Schedule was not returned by the agent");
      return created;
    },
    update: (id, payload) => mutate(() => updateSchedule(id, payload)),
    remove: (id) => mutate(() => deleteSchedule(id)),
    setEnabled: (id, enabled) => mutate(() => setScheduleEnabled(id, enabled)),
    runNow: (id) => mutate(() => runScheduleNow(id)),
  };

  return <SchedulerContext.Provider value={value}>{children}</SchedulerContext.Provider>;
}

export function useScheduler(): SchedulerContextValue {
  const value = useContext(SchedulerContext);
  if (!value) throw new Error("useScheduler must be used inside SchedulerProvider");
  return value;
}
