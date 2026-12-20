import { useSyncExternalStore } from "react";
import { appIconById, currentAppIcon, subscribeAppIcon } from "@/services/appIcon";

/** NOVA's logo, drawn with the icon chosen in Settings → Appearance. */
export function AppLogo({ className, alt = "" }: { className?: string; alt?: string }) {
  const id = useSyncExternalStore(subscribeAppIcon, currentAppIcon, currentAppIcon);
  return <img className={className} src={appIconById(id).src} alt={alt} />;
}
