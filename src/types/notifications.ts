export type NotificationSeverity = "info" | "success" | "warning" | "error";
export type NotificationTone = "neutral" | "accent" | "warning" | "error" | "success";

export interface NotificationWire {
  id: string;
  title: string;
  message: string;
  severity: NotificationSeverity;
  source_kind: string;
  read: boolean;
  created_at: string;
}

export interface NotificationStatusWire {
  total: number;
  unread: number;
}

export function notificationTone(severity: NotificationSeverity): NotificationTone {
  switch (severity) {
    case "success":
      return "success";
    case "warning":
      return "warning";
    case "error":
      return "error";
    default:
      return "accent";
  }
}

export function notificationTime(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "—";
  return `${date.toISOString().slice(5, 16).replace("T", " ")}`;
}
