import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";

const bundles = {
  msi: { directory: "msi", suffix: ".msi", updatable: true },
  nsis: { directory: "nsis", suffix: ".exe", updatable: true },
  appimage: { directory: "appimage", suffix: ".AppImage", updatable: true },
  deb: { directory: "deb", suffix: ".deb" },
  rpm: { directory: "rpm", suffix: ".rpm" },
  app: { directory: "macos", suffix: ".app.tar.gz", updatable: true },
  dmg: { directory: "dmg", suffix: ".dmg" },
};

export const releaseTargets = Object.freeze({
  "x86_64-pc-windows-msvc": { platform: "windows-x86_64", roles: ["msi", "nsis"] },
  "aarch64-pc-windows-msvc": { platform: "windows-aarch64", roles: ["nsis"] },
  "x86_64-unknown-linux-gnu": { platform: "linux-x86_64", roles: ["appimage", "deb", "rpm"] },
  "aarch64-unknown-linux-gnu": { platform: "linux-aarch64", roles: ["deb", "rpm"] },
  "x86_64-apple-darwin": { platform: "darwin-x86_64", roles: ["app", "dmg"] },
  "aarch64-apple-darwin": { platform: "darwin-aarch64", roles: ["app", "dmg"] },
});

export function releaseAssets(version, { platform, roles }) {
  return roles.map((role) => {
    const bundle = bundles[role];
    const key = `${platform}-${role}`;
    return { ...bundle, role, key, name: `AnAnDB-Studio-${version}-${key}${bundle.suffix}` };
  });
}

export async function sha256File(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}
