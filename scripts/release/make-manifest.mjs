import { mkdir, readFile, readdir, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { stableVersion } from "./versions.mjs";

const stableKeys = new Set([
  "windows-x86_64-msi",
  "windows-x86_64-nsis",
  "windows-aarch64-nsis",
  "linux-x86_64-appimage",
  "darwin-x86_64-app",
  "darwin-aarch64-app",
]);

const [, , input, output] = process.argv;
const version = stableVersion();
const tag = `v${version}`;
if (!input || !output || process.env.RELEASE_TAG !== tag) throw new Error("Release tag mismatch");

const repository = process.env.GITHUB_REPOSITORY;
if (!repository || !/^[\w.-]+\/[\w.-]+$/.test(repository)) throw new Error("Invalid release repository");
const platforms = Object.create(null);
for (const target of await readdir(input, { withFileTypes: true })) {
  if (!target.isDirectory()) continue;
  const directory = join(input, target.name);
  for (const index of (await readdir(directory)).filter((file) => /^updates-[\w-]+\.json$/.test(file))) {
    const entries = JSON.parse(await readFile(join(directory, index), "utf8"));
    for (const { key, asset } of entries) {
      if (!stableKeys.has(key) || key in platforms || !/^[\w.-]+$/.test(asset)) {
        throw new Error("Invalid or duplicate updater platform");
      }
      const packageInfo = await stat(join(directory, asset));
      if (!packageInfo.isFile() || packageInfo.size === 0) throw new Error("Missing updater artifact");
      const signature = (await readFile(join(directory, `${asset}.sig`), "utf8")).trim();
      // This verifies metadata shape and version binding. The app cryptographically verifies
      // the trusted comment and every byte before launch.
      const minisignText = Buffer.from(signature, "base64").toString("utf8");
      const signedVersion = minisignText.split("\n").find((line) => line.startsWith("trusted comment: "))
        ?.split("\t").find((field) => field.startsWith("version:"))?.slice(8);
      if (signature.length > 4096 || !/^[A-Za-z0-9+/]+={0,2}$/.test(signature) || signedVersion !== version) {
        throw new Error(`Missing version-bound signature for ${key}`);
      }
      platforms[key] = {
        url: `https://github.com/${repository}/releases/download/${tag}/${encodeURIComponent(asset)}`,
        signature,
      };
    }
  }
}
if (Object.keys(platforms).length !== stableKeys.size) throw new Error("Incomplete stable update coverage");
await mkdir(output, { recursive: true });
const manifest = { version, platforms: Object.fromEntries([...stableKeys].sort().map(key => [key, platforms[key]])) };
await writeFile(join(output, "latest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
