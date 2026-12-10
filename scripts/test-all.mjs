import { spawnSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const excludedDirectories = new Set(["node_modules", "target", "dist", ".git"]);
const npmCommand = process.platform === "win32" ? "npm.cmd" : "npm";

function findCargoManifests(directory) {
  const manifests = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (excludedDirectories.has(entry.name)) continue;
    const fullPath = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      manifests.push(...findCargoManifests(fullPath));
    } else if (entry.isFile() && entry.name === "Cargo.toml") {
      manifests.push(fullPath);
    }
  }
  return manifests;
}

function run(label, command, args = []) {
  console.log(`\n== ${label} ==`);
  const result = spawnSync(command, args, {
    cwd: root,
    stdio: "inherit",
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }
}

function runNpm(label, scriptName) {
  console.log(`\n== ${label} ==`);
  const result = spawnSync(`${npmCommand} run ${scriptName}`, {
    cwd: root,
    stdio: "inherit",
    shell: true,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }
}

// `--rust-only` runs just the Cargo suites (used by `npm run test:rust`).
const rustOnly = process.argv.includes("--rust-only");

const manifests = findCargoManifests(root).sort((a, b) =>
  path.relative(root, a).localeCompare(path.relative(root, b)),
);

console.log(`Found ${manifests.length} Cargo manifests.`);

// The desktop crate embeds the built frontend at compile time
// (tauri::generate_context! reads frontendDist = ../dist), so a fresh
// checkout must build the frontend before any Rust test can compile it.
if (!existsSync(path.join(root, "dist", "index.html"))) {
  runNpm("frontend build (dist/ missing; needed by src-tauri)", "build");
}

for (const manifest of manifests) {
  const relative = path.relative(root, manifest);
  run(`cargo test ${relative}`, "cargo", ["test", "--manifest-path", manifest]);
}

if (rustOnly) {
  console.log(`\nAll ${manifests.length} Rust manifests passed.`);
  process.exit(0);
}

runNpm("typecheck", "typecheck");
runNpm("frontend tests", "test:frontend");
runNpm("frontend build", "build");

console.log(`\nAll ${manifests.length} Rust manifests and frontend checks passed.`);
