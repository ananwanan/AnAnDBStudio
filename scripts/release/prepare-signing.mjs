import { writeFileSync } from "node:fs";
import { join } from "node:path";

function required(name) {
  const value = process.env[name];
  if (!value?.trim()) throw new Error(`Missing required release setting ${name}`);
  return value;
}

const endpoint = new URL(required("ANANDB_UPDATE_URL"));
if (endpoint.protocol !== "https:" || endpoint.port || endpoint.username || endpoint.password || endpoint.hash) {
  throw new Error("Update endpoint must be HTTPS, port 443, with no user information or fragment");
}
required("TAURI_SIGNING_PRIVATE_KEY");
const pubkey = required("ANANDB_UPDATE_PUBLIC_KEY").trim();
const config = {
  bundle: { createUpdaterArtifacts: true },
  plugins: { updater: { pubkey, endpoints: [endpoint.href], requireSignedVersion: true } },
};

if (process.platform === "win32") {
  const certificateThumbprint = required("WINDOWS_CERT_THUMBPRINT");
  if (!/^[A-F0-9]{40}$/i.test(certificateThumbprint)) throw new Error("Invalid certificate thumbprint");
  config.bundle.windows = {
    certificateThumbprint,
    digestAlgorithm: "sha256",
    timestampUrl: "http://timestamp.digicert.com",
  };
}
if (process.platform === "darwin") {
  for (const name of ["APPLE_CERTIFICATE", "APPLE_CERTIFICATE_PASSWORD", "APPLE_SIGNING_IDENTITY",
    "APPLE_API_ISSUER", "APPLE_API_KEY", "APPLE_API_KEY_PATH"]) required(name);
}
writeFileSync(join(required("RUNNER_TEMP"), "anandb-signing.json"), JSON.stringify(config), { mode: 0o600 });
