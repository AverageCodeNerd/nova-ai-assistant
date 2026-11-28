export type ProjectStatus = "active" | "paused" | "archived";

export interface Project {
  id: string;
  name: string;
  description: string;
  status: ProjectStatus;
  memoryCount: number;
  lastActivity: number;
  activity: string[];
}