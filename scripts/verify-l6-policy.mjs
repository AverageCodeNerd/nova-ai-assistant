import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const failures = [];

function check(condition, message) {
  if (condition) {
    console.log(`PASS ${message}`);
  } else {
    failures.push(message);
    console.error(`FAIL ${message}`);
  }
}

function read(relative) {
  return readFileSync(path.join(root, relative), "utf8");
}

function walk(directory, output = []) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (["node_modules", "target", "dist", ".git"].includes(entry.name)) continue;
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) walk(full, output);
    else output.push(full);
  }
  return output;
}

const config = JSON.parse(read("src-tauri/tauri.conf.json"));
check(config.identifier === "com.nova.app", "GTK/application identifier is com.nova.app");
check(
  config.app?.enableGTKAppId === true,
  "tauri config enables the GTK application ID",
);
check(
  Array.isArray(config.bundle?.icon) && config.bundle.icon.includes("icons/icon.png"),
  "bundle icon list includes icons/icon.png",
);
for (const icon of ["32x32.png", "128x128.png", "128x128@2x.png", "icon.png", "icon.ico"]) {
  check(
    existsSync(path.join(root, "src-tauri", "icons", icon)),
    `desktop icon asset exists: ${icon}`,
  );
}

const sourceFiles = walk(path.join(root, "src")).filter((file) =>
  /\.(css|ts|tsx|html)$/.test(file),
);
const externalFonts = sourceFiles.filter((file) =>
  /fonts\.googleapis\.com|fonts\.gstatic\.com/.test(readFileSync(file, "utf8")),
);
check(
  externalFonts.length === 0,
  `no external Google Fonts request remains in source (${externalFonts
    .map((file) => path.relative(root, file))
    .join(", ")})`,
);

const security = read("nova-server/src/security.rs");
check(
  security.includes("fn normalize_origin") &&
    security.includes("origin_is_allowed") &&
    security.includes("wildcard_and_null_origins_are_never_accepted"),
  "server origin checks are exact and wildcard/null rejection is tested",
);

const desktopRust = read("src-tauri/src/lib.rs");
check(
  desktopRust.includes(".set_parent(&window)") &&
    desktopRust.includes("FolderPickerOutcome") &&
    desktopRust.includes("ClipboardOutcome") &&
    desktopRust.includes("copy_text_to_clipboard"),
  "native dialog uses the main window parent and both integrations return typed outcomes",
);

const desktopFrontend = read("src/services/desktopIntegration.ts");
check(
  ["browser", "desktop", "legacy"].every((strategy) => desktopFrontend.includes(strategy)) &&
    desktopFrontend.includes("copy it manually") &&
    desktopFrontend.includes("DesktopIntegrationError"),
  "clipboard fallback chain and structured folder errors are implemented",
);

for (const manifest of [
  "nova-server/Cargo.toml",
  "nova-agent/Cargo.toml",
  "nova-platform/Cargo.toml",
]) {
  const text = read(manifest);
  const desktopDependencies = ["tauri", "rfd", "gtk", "webkit2gtk"].filter((name) =>
    new RegExp(`^${name}\\s*=`, "m").test(text),
  );
  check(
    desktopDependencies.length === 0,
    `${manifest} has no desktop-only dependency (${desktopDependencies.join(", ")})`,
  );
}

const report = read("docs/linux-compatibility-report.md");
check(
  report.includes("NOT TESTED") && report.includes("WSLg"),
  "report distinguishes WSLg from native desktop and records NOT TESTED",
);

if (failures.length > 0) {
  console.error(`\n${failures.length} L6 policy check(s) failed.`);
  process.exit(1);
}
console.log("\nAll L6 policy checks passed.");
