import React, { createContext, useContext, useState, useCallback } from "react";
import type { NavSection } from "@/types/nav";

interface AppState {
  section: NavSection;
  sidebarCollapsed: boolean;
  newChatSignal: number;
  setSection: (s: NavSection) => void;
  toggleSidebar: () => void;
  triggerNewChat: () => void;
}

const AppContext = createContext<AppState | null>(null);

export function AppProvider({ children }: { children: React.ReactNode }) {
  const [section, setSectionState] = useState<NavSection>("chat");
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [newChatSignal, setNewChatSignal] = useState(0);

  const setSection = useCallback((s: NavSection) => setSectionState(s), []);
  const toggleSidebar = useCallback(() => setSidebarCollapsed((v) => !v), []);
  const triggerNewChat = useCallback(() => {
    setSectionState("chat");
    setNewChatSignal((v) => v + 1);
  }, []);

  return (
    <AppContext.Provider value={{ section, sidebarCollapsed, newChatSignal, setSection, toggleSidebar, triggerNewChat }}>
      {children}
    </AppContext.Provider>
  );
}

export function useApp(): AppState {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error("useApp must be used within AppProvider");
  return ctx;
}