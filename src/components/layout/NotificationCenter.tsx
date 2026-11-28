import { useState } from "react";
import { Bell } from "lucide-react";
import { Badge } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { IconButton } from "@/components/ui/IconButton";
import { useNotifications } from "@/state/NotificationContext";
import {
  notificationTime,
  notificationTone,
  type NotificationWire,
} from "@/types/notifications";
import "./NotificationCenter.css";

export function NotificationCenter() {
  const { status, notifications, markRead, markAllRead, dismiss, clear } = useNotifications();
  const [open, setOpen] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const unread = status?.unread ?? 0;

  const act = async (action: () => Promise<void>) => {
    setActionError(null);
    try {
      await action();
    } catch (caught) {
      setActionError(caught instanceof Error ? caught.message : "Notification action failed");
    }
  };

  const openItem = async (item: NotificationWire) => {
    if (!item.read) await act(() => markRead(item.id));
  };

  return (
    <div className="notification-center" onBlur={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
    }}>
      <IconButton
        icon={<Bell size={16} />}
        label={`Notifications${unread > 0 ? ` (${unread} unread)` : ""}`}
        active={open}
        onClick={() => setOpen(!open)}
        className="notification-bell"
      />
      {unread > 0 && <span className="notification-count">{unread > 99 ? "99+" : unread}</span>}
      {open && (
        <div className="notification-panel">
          <div className="notification-panel-header">
            <span className="settings-row-label">Notifications</span>
            <div className="notification-panel-actions">
              <Button variant="ghost" size="sm" disabled={unread === 0} onClick={() => void act(() => markAllRead())}>
                Mark all read
              </Button>
              <Button variant="ghost" size="sm" disabled={notifications.length === 0} onClick={() => void act(() => clear())}>
                Clear
              </Button>
            </div>
          </div>
          {actionError && <div className="notification-error">{actionError}</div>}
          <div className="notification-list">
            {notifications.length === 0 ? (
              <p className="notification-empty">No local notifications.</p>
            ) : (
              notifications.map((item) => (
                <div
                  key={item.id}
                  className={`notification-item ${item.read ? "notification-item-read" : ""}`}
                  onClick={() => void openItem(item)}
                >
                  <div className="notification-item-top">
                    <Badge tone={notificationTone(item.severity)}>{item.severity}</Badge>
                    <span className="notification-time">{notificationTime(item.created_at)}</span>
                  </div>
                  <div className="notification-title">{item.title}</div>
                  <div className="notification-message">{item.message}</div>
                  <div className="notification-item-bottom">
                    <span>{item.source_kind}</span>
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={(event) => {
                        event.stopPropagation();
                        void act(() => dismiss(item.id));
                      }}
                    >
                      Dismiss
                    </Button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </div>
  );
}
