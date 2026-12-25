import { useApp } from "@/state/AppContext";
import { Button } from "@/components/ui/Button";
import { IconButton } from "@/components/ui/IconButton";
import { PanelLeftClose, Plus } from "lucide-react";
import { MessageSquare, ListTodo, Brain, Boxes, FolderKanban, Network, Settings } from "lucide-react";
import "./Sidebar.css";
import { AppLogo } from "@/components/ui/AppLogo";

const NAV_ITEMS = [
  { id: "chat" as const, label: "Chat", icon: MessageSquare },
  { id: "tasks" as const, label: "Tasks", icon: ListTodo },
  { id: "memory" as const, label: "Memory", icon: Brain },
  { id: "models" as const, label: "Models", icon: Boxes },
  { id: "projects" as const, label: "Projects", icon: FolderKanban },
  { id: "intelligence" as const, label: "Intelligence", icon: Network },
  { id: "settings" as const, label: "Settings", icon: Settings },
];

export function Sidebar() {
  const { section, setSection, sidebarCollapsed, toggleSidebar, triggerNewChat } = useApp();

  return (
    <aside className={`sidebar ${sidebarCollapsed ? "sidebar-collapsed" : ""}`}>
      <div className="sidebar-header">
        {sidebarCollapsed ? (
          <IconButton
            icon={<AppLogo className="sidebar-logo sidebar-logo-collapsed" alt="NOVA" />}
            label="Expand sidebar"
            onClick={toggleSidebar}
          />
        ) : (
          <>
            <AppLogo className="sidebar-logo" alt="" />
            <span className="sidebar-brand">NOVA</span>
            <IconButton icon={<PanelLeftClose />} label="Collapse sidebar" onClick={toggleSidebar} />
          </>
        )}
      </div>

      <nav className="sidebar-nav">
        {NAV_ITEMS.map((item) => {
          const Icon = item.icon;
          const active = section === item.id;
          return (
            <button
              key={item.id}
              className={`nav-item ${active ? "nav-item-active" : ""}`}
              onClick={() => setSection(item.id)}
              title={sidebarCollapsed ? item.label : undefined}
            >
              <Icon className="nav-icon" />
              {!sidebarCollapsed && <span className="nav-label">{item.label}</span>}
            </button>
          );
        })}
      </nav>

      <div className="sidebar-footer">
        {!sidebarCollapsed && (
          <Button variant="secondary" size="sm" icon={<Plus />} className="sidebar-new" onClick={triggerNewChat}>
            New chat
          </Button>
        )}
      </div>
    </aside>
  );
}