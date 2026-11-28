import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import {
  clearNotifications,
  dismissNotification,
  getNotificationStatus,
  listNotifications,
  markAllNotificationsRead,
  markNotificationRead,
} from "@/services/agentService";
import { useAgent } from "@/state/AgentContext";
import type { NotificationStatusWire, NotificationWire } from "@/types/notifications";

interface NotificationContextValue {
  status: NotificationStatusWire | null;
  notifications: NotificationWire[];
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  markRead: (id: string) => Promise<void>;
  markAllRead: () => Promise<void>;
  dismiss: (id: string) => Promise<void>;
  clear: () => Promise<void>;
}

const NotificationContext = createContext<NotificationContextValue | null>(null);

export function NotificationProvider({ children }: { children: React.ReactNode }) {
  const { lastEvent, connected } = useAgent();
  const [status, setStatus] = useState<NotificationStatusWire | null>(null);
  const [notifications, setNotifications] = useState<NotificationWire[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    const [nextStatus, nextNotifications] = await Promise.all([
      getNotificationStatus(),
      listNotifications(100),
    ]);
    setStatus(nextStatus);
    setNotifications(nextNotifications ?? []);
    setError(nextStatus ? null : "Notification center unavailable");
    setLoading(false);
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh, connected]);

  useEffect(() => {
    if (lastEvent) void refresh();
  }, [lastEvent, refresh]);

  const mutate = useCallback(
    async (action: () => Promise<unknown>) => {
      try {
        await action();
        await refresh();
      } catch (caught) {
        setError(caught instanceof Error ? caught.message : "Notification request failed");
        await refresh();
        throw caught;
      }
    },
    [refresh]
  );

  const value: NotificationContextValue = {
    status,
    notifications,
    loading,
    error,
    refresh,
    markRead: (id) => mutate(() => markNotificationRead(id)),
    markAllRead: () => mutate(() => markAllNotificationsRead()),
    dismiss: (id) => mutate(() => dismissNotification(id)),
    clear: () => mutate(() => clearNotifications()),
  };

  return <NotificationContext.Provider value={value}>{children}</NotificationContext.Provider>;
}

export function useNotifications(): NotificationContextValue {
  const value = useContext(NotificationContext);
  if (!value) throw new Error("useNotifications must be used inside NotificationProvider");
  return value;
}
