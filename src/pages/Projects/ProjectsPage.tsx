import { useState } from "react";
import { MOCK_PROJECTS } from "@/services/mockData";
import type { Project } from "@/types/projects";
import { Card } from "@/components/ui/Card";
import { Badge } from "@/components/ui/Badge";
import { FolderKanban, Clock } from "lucide-react";
import "./ProjectsPage.css";

export function ProjectsPage() {
  const [projects] = useState<Project[]>(MOCK_PROJECTS);
  const [selectedId, setSelectedId] = useState<string | null>(MOCK_PROJECTS[0]?.id ?? null);
  const selected = projects.find((p) => p.id === selectedId) ?? null;

  return (
    <div className="projects-page">
      <div className="projects-grid">
        {projects.map((p) => (
          <Card
            key={p.id}
            selected={p.id === selectedId}
            onClick={() => setSelectedId(p.id)}
            padding="md"
          >
            <div className="project-card">
              <div className="project-card-header">
                <FolderKanban size={16} className="project-icon" />
                <span className="project-name">{p.name}</span>
                <Badge tone={p.status === "active" ? "success" : p.status === "paused" ? "warning" : "neutral"}>
                  {p.status}
                </Badge>
              </div>
              <p className="project-desc">{p.description}</p>
              <div className="project-meta">
                <span>{p.memoryCount} memories</span>
                <span><Clock size={11} /> {formatTime(p.lastActivity)}</span>
              </div>
            </div>
          </Card>
        ))}
      </div>

      {selected && (
        <aside className="project-detail">
          <h2 className="project-detail-title">{selected.name}</h2>
          <p className="project-detail-desc">{selected.description}</p>
          <div className="project-detail-section">
            <div className="project-detail-label">Status</div>
            <Badge tone={selected.status === "active" ? "success" : selected.status === "paused" ? "warning" : "neutral"}>
              {selected.status}
            </Badge>
          </div>
          <div className="project-detail-section">
            <div className="project-detail-label">Associated memory</div>
            <div className="project-detail-value">{selected.memoryCount} items</div>
          </div>
          <div className="project-detail-section">
            <div className="project-detail-label">Recent activity</div>
            <ul className="project-activity">
              {selected.activity.map((a, i) => (
                <li key={i}>{a}</li>
              ))}
            </ul>
          </div>
          <div className="project-detail-section">
            <div className="project-detail-label">Last activity</div>
            <div className="project-detail-value">{new Date(selected.lastActivity).toLocaleString()}</div>
          </div>
        </aside>
      )}
    </div>
  );
}

function formatTime(ts: number): string {
  const diff = Date.now() - ts;
  if (diff < 1000 * 60 * 60) return `${Math.round(diff / 60000)}m ago`;
  if (diff < 1000 * 60 * 60 * 24) return `${Math.round(diff / 3600000)}h ago`;
  return `${Math.round(diff / 86400000)}d ago`;
}