import { AppProvider, useApp } from "@/state/AppContext";
import { AgentProvider } from "@/state/AgentContext";
import { AutomationProvider } from "@/state/AutomationContext";
import { PrivacyProvider } from "@/state/PrivacyContext";
import { ImprovementProvider } from "@/state/ImprovementContext";
import { IntelligenceProvider } from "@/state/IntelligenceContext";
import { SchedulerProvider } from "@/state/SchedulerContext";
import { MonitorProvider } from "@/state/MonitorContext";
import { NotificationProvider } from "@/state/NotificationContext";
import { Sidebar } from "@/components/layout/Sidebar";
import { TopBar } from "@/components/layout/TopBar";
import { PrivacyGate } from "@/components/layout/PrivacyGate";
import { StartupGate } from "@/components/layout/StartupGate";
import { UpdateBanner } from "@/components/layout/UpdateBanner";
import { UpdateProvider } from "@/state/UpdateContext";
import { ThemeProvider } from "@/state/ThemeContext";
import { ConversationProvider } from "@/state/ConversationContext";
import { ChatPage } from "@/pages/Chat/ChatPage";
import { TasksPage } from "@/pages/Tasks/TasksPage";
import { MemoryPage } from "@/pages/Memory/MemoryPage";
import { ModelsPage } from "@/pages/Models/ModelsPage";
import { ProjectsPage } from "@/pages/Projects/ProjectsPage";
import { IntelligencePage } from "@/pages/Intelligence/IntelligencePage";
import { SettingsPage } from "@/pages/Settings/SettingsPage";
import "./styles/app.css";

function Workspace() {
  const { section } = useApp();
  switch (section) {
    case "chat":
      return <ChatPage />;
    case "tasks":
      return <TasksPage />;
    case "memory":
      return <MemoryPage />;
    case "models":
      return <ModelsPage />;
    case "projects":
      return <ProjectsPage />;
    case "intelligence":
      return <IntelligencePage />;
    case "settings":
      return <SettingsPage />;
    default:
      return null;
  }
}

function Shell() {
  return (
    <StartupGate>
      <PrivacyGate>
        <div className="app-shell">
          <Sidebar />
          <div className="app-main">
            <TopBar />
            <UpdateBanner />
            <main className="app-content">
              <Workspace />
            </main>
          </div>
        </div>
      </PrivacyGate>
    </StartupGate>
  );
}

export default function App() {
  return (
    <ThemeProvider>
    <AppProvider>
      <AgentProvider>
        <AutomationProvider>
          <PrivacyProvider>
            <UpdateProvider>
            <ImprovementProvider>
              <IntelligenceProvider>
                <SchedulerProvider>
                  <MonitorProvider>
                    <NotificationProvider>
                      <ConversationProvider>
                        <Shell />
                      </ConversationProvider>
                    </NotificationProvider>
                  </MonitorProvider>
                </SchedulerProvider>
              </IntelligenceProvider>
            </ImprovementProvider>
            </UpdateProvider>
          </PrivacyProvider>
        </AutomationProvider>
      </AgentProvider>
    </AppProvider>
    </ThemeProvider>
  );
}