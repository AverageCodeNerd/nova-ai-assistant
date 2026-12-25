import { useApp } from "@/state/AppContext";
import { useAgent } from "@/state/AgentContext";
import { useAutomation } from "@/state/AutomationContext";
import { IconButton } from "@/components/ui/IconButton";
import { Badge } from "@/components/ui/Badge";
import { NotificationCenter } from "@/components/layout/NotificationCenter";
import { connectionBaseUrl, connectionMode } from "@/services/novaTransport";
import { Settings, Search, Pause, Play } from "lucide-react";
import "./TopBar.css";

const SECTION_LABELS: Record<string, string> = {
  chat: "Chat",
  tasks: "Tasks",
  memory: "Memory",
  models: "Models",
  projects: "Projects",
  intelligence: "Intelligence",
  settings: "Settings",
};

export function TopBar() {
  const { section, setSection } = useApp();
  const { connected, status } = useAgent();
  const { status: automation, pause, resume } = useAutomation();

  return (
    <header className="topbar">
      <div className="topbar-left">
        <span className="topbar-title">{SECTION_LABELS[section]}</span>
      </div>

      <div className="topbar-center">
        <div className="topbar-status">
          <span className={`status-dot ${connected ? "status-dot-ok" : "status-dot-err"}`} />
          <span className="status-text">
            {connectionMode() === "remote"
              ? connected
                ? `Server ${status?.state ?? "connected"}`
                : "Server disconnected"
              : connected
                ? `Agent ${status?.state ?? "connected"}`
                : "Agent unavailable"}
          </span>
          {connectionMode() === "remote" && (
            <span className="topbar-target" title="Connected server">
              {connectionBaseUrl()}
            </span>
          )}
        </div>
        <Badge tone={automation?.paused ? "warning" : "accent"}>
          {automation ? `${automation.modeLabel} · ${automation.statusLabel}` : "Automation"}
        </Badge>
      </div>

      <div className="topbar-right">
        <NotificationCenter />
        <IconButton
          icon={automation?.paused ? <Play /> : <Pause />}
          label={automation?.paused ? "Resume all activity" : "Pause all activity"}
          disabled={!connected || !automation}
          onClick={() => void (automation?.paused ? resume() : pause())}
        />
        <IconButton icon={<Search />} label="Search" onClick={() => setSection("memory")} />
        <IconButton icon={<Settings />} label="Settings" onClick={() => setSection("settings")} />
      </div>
    </header>
  );
}