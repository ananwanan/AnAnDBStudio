import { mkdir, readFile, readdir, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { releaseAssets, releaseTargets, sha256File } from "./assets.mjs";
import { stableVersion } from "./versions.mjs";

const [, , input, output] = process.argv;
const version = stableVersion();
const tag = `v${version}`;
if (!input || !output || process.env.RELEASE_TAG !== tag) throw new Error("Release tag mismatch");

const repository = process.env.GITHUB_REPOSITORY;
if (!repository || !/^[\w.-]+\/[\w.-]+$/.test(repository)) throw new Error("Invalid release repository");

function exactSet(actual, expected, message) {
  if (actual.length !== expected.length || [...actual].sort().join("\n") !== [...expected].sort().join("\n")) {
    throw new Error(message);
  }
}

async function verifyChecksums(directory, checksumFile, assets) {
  const lines = (await readFile(join(directory, checksumFile), "utf8")).trim().split(/\r?\n/);
  const hashes = new Map();
  for (const line of lines) {
    const match = /^([a-f0-9]{64}) {2}([\w.-]+)$/.exec(line);
    if (!match || hashes.has(match[2])) throw new Error(`Invalid checksum inventory ${checksumFile}`);
    const [, hash, name] = match;
    hashes.set(name, hash);
  }
  exactSet([...hashes.keys()], assets, `Incomplete checksum inventory ${checksumFile}`);

  for (const [name, hash] of hashes) {
    const path = join(directory, name);
    if ((await stat(path)).size === 0 || await sha256File(path) !== hash) {
      throw new Error(`Package checksum mismatch for ${name}`);
    }
  }
  return lines;
}

async function readSignature(directory, asset) {
  const signaturePath = join(directory, `${asset.name}.sig`);
  if ((await stat(signaturePath)).size > 4096) throw new Error(`Invalid signature for ${asset.key}`);
  const signature = (await readFile(signaturePath, "utf8")).trim();
  const minisignText = Buffer.from(signature, "base64").toString("utf8");
  const signedVersion = minisignText.split("\n").find((line) => line.startsWith("trusted comment: "))
    ?.split("\t").find((field) => field.startsWith("version:"))?.slice(8);
  // The app verifies the signature and version cryptographically before installing.
  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(signature) || signedVersion !== version) {
    throw new Error(`Missing version-bound signature for ${asset.key}`);
  }
  return signature;
}

const targetDirectories = Object.keys(releaseTargets).map((target) => `anandb-packages-${target}`);
const downloaded = await readdir(input, { withFileTypes: true });
exactSet(downloaded.filter((entry) => entry.isDirectory()).map((entry) => entry.name),
  targetDirectories, "Incomplete signed release target coverage");

const platforms = {};
const checksums = [];
for (const [target, spec] of Object.entries(releaseTargets)) {
  const directory = join(input, `anandb-packages-${target}`);
  const checksumFile = `SHA256SUMS-${spec.platform}.txt`;
  const assets = releaseAssets(version, spec);
  const files = assets.flatMap((asset) => asset.updatable ? [asset.name, `${asset.name}.sig`] : [asset.name]);
  const entries = await readdir(directory, { withFileTypes: true });
  if (entries.some((entry) => !entry.isFile())) throw new Error(`Unexpected release artifact type for ${target}`);
  exactSet(entries.map((entry) => entry.name), [...files, checksumFile], `Incomplete release assets for ${target}`);
  checksums.push(...await verifyChecksums(directory, checksumFile, files));

  for (const asset of assets.filter((asset) => asset.updatable)) {
    if ((await stat(join(directory, asset.name))).size > 128 * 1024 * 1024) {
      throw new Error(`${asset.name} exceeds the updater limit`);
    }
    platforms[asset.key] = {
      url: `https://github.com/${repository}/releases/download/${tag}/${encodeURIComponent(asset.name)}`,
      signature: await readSignature(directory, asset),
    };
  }
}

await mkdir(output, { recursive: true });
const manifestPath = join(output, "latest.json");
await writeFile(manifestPath, `${JSON.stringify({ version, platforms }, null, 2)}\n`);
checksums.push(`${await sha256File(manifestPath)}  latest.json`);
await writeFile(join(output, "SHA256SUMS.txt"), `${checksums.sort().join("\n")}\n`);
