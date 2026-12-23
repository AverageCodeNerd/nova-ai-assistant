import { useState } from "react";
import { useConversations } from "@/state/ConversationContext";
import { Button } from "@/components/ui/Button";
import { Toggle } from "@/components/ui/Toggle";

/** Settings → Chats: whether conversations are saved, and deleting them all. */
export function ChatsSection() {
  const { conversations, saving, error, setSaving, removeAll } = useConversations();
  const [busy, setBusy] = useState(false);
  const count = conversations.length;
  const available = saving === "on" || saving === "off";

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    await action();
    setBusy(false);
  };

  const deleteAll = () => {
    if (window.confirm("Delete all chats?\n\nThis can't be undone. Memories NOVA saved from them are kept.")) {
      void run(removeAll);
    }
  };

  return (
    <section className="settings-section" id="sec-chats">
      <h2 className="settings-section-title">Chats</h2>
      <p className="settings-section-desc">
        Chats are saved in NOVA's data folder on this computer. They are not encrypted, so anyone who can use your
        computer account can read them.
      </p>
      <div className="settings-row">
        <div>
          <div className="settings-row-label">Save chats</div>
          <div className="settings-row-desc">
            {saving === "unavailable"
              ? "Chats can't be saved over this connection. They disappear when NOVA closes."
              : saving === "loading"
                ? "Connect to the NOVA engine to change this."
                : "When off, new messages disappear when NOVA closes. Chats already saved stay until you delete them."}
          </div>
        </div>
        <Toggle
          label="Save chats"
          checked={saving === "on"}
          disabled={busy || !available}
          onChange={(on) => void run(() => setSaving(on))}
        />
      </div>
      <div className="settings-row">
        <div>
          <div className="settings-row-label">Delete all chats</div>
          <div className="settings-row-desc">
            {count === 0 ? "There are no chats." : `${count} ${count === 1 ? "chat" : "chats"}`}
          </div>
        </div>
        <Button variant="danger" size="sm" disabled={busy || saving === "loading" || count === 0} onClick={deleteAll}>
          Delete all
        </Button>
      </div>
      {error && <div className="settings-error">{error}</div>}
    </section>
  );
}
