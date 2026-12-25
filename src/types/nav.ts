import type { LucideIcon } from "lucide-react";

export type NavSection = "chat" | "tasks" | "memory" | "models" | "projects" | "intelligence" | "settings";

export interface NavItem {
  id: NavSection;
  label: string;
  icon: LucideIcon;
}