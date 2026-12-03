import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { copyFile, mkdir, readdir, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { stableVersion } from "./versions.mjs";

const targets = {
  "x86_64-pc-windows-msvc": "windows-x86_64",
  "aarch64-pc-windows-msvc": "windows-aarch64",
  "x86_64-unknown-linux-gnu": "linux-x86_64",
  "aarch64-unknown-linux-gnu": "linux-aarch64",
  "x86_64-apple-darwin": "darwin-x86_64",
  "aarch64-apple-darwin": "darwin-aarch64",
};
const bundles = {
  msi: { dir: "msi", suffix: ".msi", updatable: true },
  nsis: { dir: "nsis", suffix: ".exe", updatable: true },
  appimage: { dir: "appimage", suffix: ".AppImage", updatable: true },
  deb: { dir: "deb", suffix: ".deb" },
  rpm: { dir: "rpm", suffix: ".rpm" },
  app: { dir: "macos", suffix: ".app.tar.gz", updatable: true },
  dmg: { dir: "dmg", suffix: ".dmg" },
};

const target = process.env.BUNDLE_TARGET;
const platform = targets[target];
const selected = (process.env.BUNDLE_TYPES ?? "").split(" ").filter(Boolean);
if (!platform || !selected.length || selected.some((bundle) => !Object.hasOwn(bundles, bundle))) {
  throw new Error("Unsupported release artifact target");
}

const signed = process.env.SIGNED === "true";
const version = stableVersion();
const output = "release-artifacts";
const root = join("target", target, "release", "bundle");
const checksums = [];
const updates = [];
await mkdir(output, { recursive: true });

async function copy(source, asset) {
  const destination = join(output, asset);
  await copyFile(source, destination);
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(destination)) hash.update(chunk);
  checksums.push(`${hash.digest("hex")}  ${asset}`);
}

for (const role of selected) {
  const { dir, suffix, updatable } = bundles[role];
  const directory = join(root, dir);
  if (role === "app") {
    const app = await stat(join(directory, "AnAnDB Studio.app"));
    if (!app.isDirectory()) throw new Error("Expected a macOS application bundle");
    if (!signed) continue; // The DMG contains this app.
  }
  const matches = (await readdir(directory)).filter((file) => file.endsWith(suffix));
  if (matches.length !== 1) throw new Error(`Expected one ${role} package for ${target}`);
  const path = join(directory, matches[0]);
  const asset = `AnAnDB-Studio-${version}-${platform}-${role}${suffix}`;
  if ((await stat(path)).size === 0) throw new Error(`Empty package for ${target}`);
  await copy(path, asset);
  if (signed && updatable) {
    if ((await stat(path)).size > 128 * 1024 * 1024) throw new Error(`${asset} exceeds the updater limit`);
    await copy(`${path}.sig`, `${asset}.sig`);
    updates.push({ key: `${platform}-${role}`, asset });
  }
}
await writeFile(join(output, `SHA256SUMS-${platform}.txt`), `${checksums.join("\n")}\n`);
if (updates.length) {
  await writeFile(join(output, `updates-${platform}.json`), JSON.stringify(updates));
}
