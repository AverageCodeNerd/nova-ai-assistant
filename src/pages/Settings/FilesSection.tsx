import { useEffect, useState } from "react";
import { FolderOpen, X } from "lucide-react";
import { useAgent } from "@/state/AgentContext";
import {
  addTrustedDirectory,
  getTaskPermissions,
  pickMemoryDirectory,
  removeTrustedDirectory,
} from "@/services/agentService";
import { isDesktopRuntime } from "@/services/novaTransport";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import "./FilesSection.css";

/** Settings → Files: the folders NOVA may read and change, in chat and Tasks. */
export function FilesSection() {
  const { connected } = useAgent();
  const [folders, setFolders] = useState<string[] | null>(null);
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!connected) {
      setFolders(null);
      return;
    }
    let cancelled = false;
    void getTaskPermissions().then((settings) => {
      if (!cancelled) setFolders(settings?.trusted_directories ?? null);
    });
    return () => {
      cancelled = true;
    };
  }, [connected]);

  const add = async (value: string) => {
    const trimmed = value.trim();
    if (!trimmed) return;
    setBusy(true);
    setError("");
    try {
      const result = await addTrustedDirectory(trimmed);
      setFolders(result.settings.trusted_directories);
      setPath("");
    } catch (e) {
      setError(e instanceof Error ? e.message : "The folder could not be added.");
    } finally {
      setBusy(false);
    }
  };

  const browse = async () => {
    setError("");
    try {
      const picked = await pickMemoryDirectory();
      if (picked) await add(picked);
    } catch (e) {
      setError(e instanceof Error ? e.message : "The folder picker is not available.");
    }
  };

  const remove = async (folder: string) => {
    setBusy(true);
    setError("");
    try {
      const result = await removeTrustedDirectory(folder);
      setFolders(result.settings.trusted_directories);
    } catch (e) {
      setError(e instanceof Error ? e.message : "The folder could not be removed.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="settings-section" id="sec-files">
      <h2 className="settings-section-title">Files</h2>
      <p className="settings-section-desc">
        Folders NOVA may work in when you turn on <strong>Files</strong> in chat, and when it runs Tasks. NOVA
        can read anything inside these folders without asking. Creating, editing, moving and deleting files
        always waits for your approval, and deleted files go to the trash. System folders and your whole home
        folder can't be added.
      </p>

      {!connected ? (
        <p className="settings-row-desc">Connect to the NOVA engine to manage folders.</p>
      ) : folders === null ? (
        <p className="settings-row-desc">Loading…</p>
      ) : (
        <ul className="files-list" aria-label="Shared folders">
          {folders.length === 0 && <li className="files-empty">No folders are shared yet.</li>}
          {folders.map((folder) => (
            <li key={folder} className="files-item">
              <FolderOpen size={14} aria-hidden="true" />
              <span className="files-path" title={folder}>
                {folder}
              </span>
              <Button
                variant="ghost"
                size="sm"
                disabled={busy}
                onClick={() => void remove(folder)}
                aria-label={`Stop sharing ${folder}`}
              >
                <X size={14} />
              </Button>
            </li>
          ))}
        </ul>
      )}

      {connected && folders !== null && (
        <form
          className="files-add"
          onSubmit={(e) => {
            e.preventDefault();
            void add(path);
          }}
        >
          <Input
            placeholder="/home/you/Documents/notes"
            value={path}
            onChange={(e) => setPath(e.target.value)}
            aria-label="Folder path"
          />
          <Button type="submit" variant="secondary" size="sm" disabled={busy || !path.trim()}>
            Add
          </Button>
          {isDesktopRuntime() && (
            <Button type="button" variant="secondary" size="sm" disabled={busy} onClick={() => void browse()}>
              Browse…
            </Button>
          )}
        </form>
      )}
      {error && <div className="settings-row-desc providers-message-error">{error}</div>}
    </section>
  );
}
