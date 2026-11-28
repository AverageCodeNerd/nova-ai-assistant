export type ServerUrlValidation =
  | { ok: true; url: string }
  | { ok: false; error: string };

const LOOPBACK_HOSTS = new Set(["127.0.0.1", "localhost", "::1", "[::1]"]);

/** Validate a dashboard server URL without ever accepting embedded credentials. */
export function validateServerUrl(raw: string): ServerUrlValidation {
  const value = raw.trim();
  if (!value) {
    return { ok: false, error: "Enter the full server URL." };
  }

  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return { ok: false, error: "Enter a valid server URL, for example https://nova.internal:8765." };
  }

  if (parsed.username || parsed.password) {
    return { ok: false, error: "Do not put credentials in the server URL. Use the token field." };
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return { ok: false, error: "Only http and https server URLs are supported." };
  }

  const host = parsed.hostname.toLowerCase();
  const loopback = LOOPBACK_HOSTS.has(host);
  if (parsed.protocol === "http:" && !loopback) {
    return { ok: false, error: "Plain HTTP is only allowed for loopback. Use HTTPS for remote servers." };
  }
  if (parsed.pathname !== "/" || parsed.search || parsed.hash) {
    return { ok: false, error: "Use only the scheme, host, and port in the server URL." };
  }

  return { ok: true, url: parsed.toString().replace(/\/$/, "") };
}
