import { copyFile, mkdir, readdir, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { releaseAssets, releaseTargets, sha256File } from "./assets.mjs";
import { stableVersion } from "./versions.mjs";

const target = process.env.BUNDLE_TARGET;
const spec = Object.hasOwn(releaseTargets, target) ? releaseTargets[target] : undefined;
const selected = (process.env.BUNDLE_TYPES ?? "").trim().split(/\s+/);
if (!spec || [...selected].sort().join(" ") !== [...spec.roles].sort().join(" ")) {
  throw new Error("Unexpected release artifact target or package selection");
}

const signed = process.env.SIGNED === "true";
const output = "release-artifacts";
const root = join("target", target, "release", "bundle");
const checksums = [];
await mkdir(output, { recursive: true });

async function copy(source, name) {
  const destination = join(output, name);
  await copyFile(source, destination);
  checksums.push(`${await sha256File(destination)}  ${name}`);
}

for (const asset of releaseAssets(stableVersion(), spec)) {
  const directory = join(root, asset.directory);
  if (asset.role === "app") {
    const app = await stat(join(directory, "AnAnDB Studio.app"));
    if (!app.isDirectory()) throw new Error("Expected a macOS application bundle");
    if (!signed) continue; // The DMG contains this app.
  }
  const matches = (await readdir(directory, { withFileTypes: true }))
    .filter((entry) => entry.isFile() && entry.name.endsWith(asset.suffix));
  if (matches.length !== 1) throw new Error(`Expected one ${asset.role} package for ${target}`);
  const path = join(directory, matches[0].name);
  const { size } = await stat(path);
  if (size === 0) throw new Error(`Empty package for ${target}`);
  if (signed && asset.updatable && size > 128 * 1024 * 1024) {
    throw new Error(`${asset.name} exceeds the updater limit`);
  }
  await copy(path, asset.name);
  if (signed && asset.updatable) {
    await copy(`${path}.sig`, `${asset.name}.sig`);
  }
}
await writeFile(join(output, `SHA256SUMS-${spec.platform}.txt`), `${checksums.join("\n")}\n`);
