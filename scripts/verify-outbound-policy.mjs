import { readFileSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const failures = [];

function read(relative) {
  return readFileSync(path.join(root, relative), "utf8");
}

function check(condition, message) {
  if (condition) {
    console.log(`PASS ${message}`);
  } else {
    failures.push(message);
    console.error(`FAIL ${message}`);
  }
}

function reqwestDeclaration(relative) {
  const text = read(relative);
  const match = text.match(/reqwest\s*=\s*\{([\s\S]*?)\}/);
  return match ? match[1] : null;
}

function walkRustFiles(directory, output = []) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (["node_modules", "target", "dist", ".git"].includes(entry.name)) continue;
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      walkRustFiles(full, output);
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      output.push(full);
    }
  }
  return output;
}

const platform = reqwestDeclaration("nova-platform/Cargo.toml") ?? "";
const models = reqwestDeclaration("nova-models/Cargo.toml") ?? "";
const memory = reqwestDeclaration("nova-memory/Cargo.toml") ?? "";

check(
  platform.includes("default-features = false") &&
    platform.includes("rustls-tls-native-roots") &&
    platform.includes("rustls-tls-webpki-roots") &&
    platform.includes("system-proxy") &&
    !platform.includes("default-tls") &&
    !platform.includes("native-tls"),
  "nova-platform pins reqwest to rustls with native + bundled roots and explicit proxy support",
);
check(
  models.includes("default-features = false") && !models.includes("native-tls"),
  "nova-models does not enable reqwest default/native TLS",
);
check(
  memory.includes("default-features = false") && !memory.includes("native-tls"),
  "nova-memory does not enable reqwest default/native TLS",
);
check(
  read("nova-models/Cargo.toml").includes('nova-platform = { path = "../nova-platform" }'),
  "nova-models depends on the shared platform policy",
);
check(
  read("nova-memory/Cargo.toml").includes('nova-platform = { path = "../nova-platform" }'),
  "nova-memory depends on the shared platform policy",
);

const directReqwestManifests = walkRustFiles(root)
  .map((file) => path.relative(root, file).split(path.sep)[0])
  .filter((name, index, values) => values.indexOf(name) === index)
  .map((name) => path.join(root, name, "Cargo.toml"))
  .filter((manifest) => statSync(manifest, { throwIfNoEntry: false })?.isFile())
  .filter((manifest) => /reqwest\s*=/.test(readFileSync(manifest, "utf8")))
  .map((manifest) => path.relative(root, manifest).replaceAll(path.sep, "/"));

check(
  directReqwestManifests.sort().join(",") ===
    ["nova-memory/Cargo.toml", "nova-models/Cargo.toml", "nova-platform/Cargo.toml"].join(","),
  `only the three policy-owned manifests declare reqwest directly (${directReqwestManifests.join(", ")})`,
);

const rustFiles = walkRustFiles(root);
const builderFiles = rustFiles
  .filter((file) => /reqwest::Client::builder|Client::builder\(/.test(readFileSync(file, "utf8")))
  .map((file) => path.relative(root, file).replaceAll(path.sep, "/"));
check(
  builderFiles.length === 1 && builderFiles[0] === "nova-platform/src/outbound.rs",
  `all reqwest client builders are centralized (${builderFiles.join(", ")})`,
);

const insecureFiles = rustFiles
  .filter((file) => /danger_accept_invalid/.test(readFileSync(file, "utf8")))
  .map((file) => path.relative(root, file).replaceAll(path.sep, "/"));
check(
  insecureFiles.length === 0,
  `no certificate or hostname verification bypass exists (${insecureFiles.join(", ")})`,
);

for (const client of ["nova-models/src/ollama.rs", "nova-memory/src/embeddings.rs"]) {
  const text = read(client);
  check(
    text.includes("OutboundPolicy") && text.includes("validate_provider_base_url"),
    `${client} uses the shared policy and provider URL validation`,
  );
}

check(
  read("nova-models/src/ollama.rs").includes("http://127.0.0.1:11434") &&
    (read("nova-memory/src/embeddings.rs").includes("http://127.0.0.1:11434") ||
      read("nova-platform/src/outbound.rs").includes("http://127.0.0.1:11434")),
  "local Ollama default remains http://127.0.0.1:11434",
);

const policy = read("nova-platform/src/outbound.rs");
check(
  policy.includes("same_origin_redirect_policy") &&
    policy.includes("NetworkFailureKind") &&
    policy.includes("with_ca_pem_file") &&
    policy.includes("with_proxy"),
  "shared policy documents/enforces same-origin redirects, typed errors, custom CA and proxy modes",
);

if (failures.length > 0) {
  console.error(`\n${failures.length} outbound policy check(s) failed.`);
  process.exit(1);
}
console.log("\nAll outbound policy checks passed.");
