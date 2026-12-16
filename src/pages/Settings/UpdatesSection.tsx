import { Badge } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Toggle } from "@/components/ui/Toggle";
import { DOWNLOAD_URL, canSelfInstall, installNote, lastUpdateCheck, progressText } from "@/services/updates";
import { useUpdates } from "@/state/UpdateContext";

export function UpdatesSection() {
  const { supported, enabled, setEnabled, status, update, progress, error, currentVersion, check, install } =
    useUpdates();

  if (!supported) {
    return (
      <section className="settings-section" id="sec-updates">
        <h2 className="settings-section-title">Updates</h2>
        <p className="settings-section-desc">Updates are installed by the NOVA desktop app.</p>
      </section>
    );
  }

  const last = lastUpdateCheck();
  const statusText = (() => {
    switch (status) {
      case "checking":
        return "Checking…";
      case "up_to_date":
        return "NOVA is up to date.";
      case "available":
        return update ? `NOVA ${update.version} is available. ${installNote(update.install_kind)}` : "";
      case "installing":
        return progressText(progress);
      case "error":
        return error ?? "The update check failed.";
      default:
        return last ? `Last checked ${new Date(last).toLocaleString()}.` : "Not checked yet.";
    }
  })();

  return (
    <section className="settings-section" id="sec-updates">
      <h2 className="settings-section-title">Updates</h2>
      <p className="settings-section-desc">
        NOVA can update itself, so you do not need to download a new installer. Updates come from the
        project's GitHub Releases and are installed only after their signature is verified and you click
        Install.
      </p>
      <div className="settings-row">
        <div>
          <div className="settings-row-label">Check for updates automatically</div>
          <div className="settings-row-desc">
            At start-up and once a day, NOVA downloads a small version file from GitHub. Nothing about you
            or your data is sent.
          </div>
        </div>
        <Toggle checked={enabled} onChange={setEnabled} label="Check for updates automatically" />
      </div>
      <div className="settings-row">
        <div>
          <div className="settings-row-label">
            Version {currentVersion ?? "…"}{" "}
            {status === "available" && <Badge tone="accent">Update available</Badge>}
          </div>
          <div className="settings-row-desc">{statusText}</div>
          {status === "available" && error && <div className="settings-row-desc providers-message-error">{error}</div>}
        </div>
        {status === "available" && update && !canSelfInstall(update.install_kind) ? (
          <a className="btn btn-primary btn-sm" href={DOWNLOAD_URL} target="_blank" rel="noreferrer">
            Download
          </a>
        ) : status === "available" ? (
          <Button variant="primary" size="sm" onClick={() => void install()}>
            Install and restart
          </Button>
        ) : (
          <Button
            variant="secondary"
            size="sm"
            disabled={status === "checking" || status === "installing"}
            onClick={() => void check()}
          >
            Check now
          </Button>
        )}
      </div>
    </section>
  );
}
