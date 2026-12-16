import { Download } from "lucide-react";
import { Button } from "@/components/ui/Button";
import { DOWNLOAD_URL, canSelfInstall, installNote, progressText } from "@/services/updates";
import { useUpdates } from "@/state/UpdateContext";
import "./UpdateBanner.css";

/** A slim bar under the top bar when a newer NOVA is available. */
export function UpdateBanner() {
  const { bannerVisible, update, status, progress, error, install, dismiss } = useUpdates();
  if (!bannerVisible || !update) return null;
  const installing = status === "installing";

  return (
    <div className="update-banner" role="status">
      <Download size={14} />
      <div className="update-banner-text">
        <strong>NOVA {update.version} is available</strong>
        <span>
          {installing ? progressText(progress) : `You have ${update.current_version}. ${installNote(update.install_kind)}`}
        </span>
        {error && <span className="update-banner-error">{error}</span>}
      </div>
      <div className="update-banner-actions">
        <a
          className="update-banner-link"
          href="https://github.com/AverageCodeNerd/nova-ai-assistant/releases/latest"
          target="_blank"
          rel="noreferrer"
        >
          What's new
        </a>
        {!installing && (
          <Button variant="ghost" size="sm" onClick={dismiss}>
            Later
          </Button>
        )}
        {canSelfInstall(update.install_kind) ? (
          <Button variant="primary" size="sm" disabled={installing} onClick={() => void install()}>
            {installing ? "Updating…" : "Install and restart"}
          </Button>
        ) : (
          <a className="btn btn-primary btn-sm" href={DOWNLOAD_URL} target="_blank" rel="noreferrer">
            Download
          </a>
        )}
      </div>
    </div>
  );
}
