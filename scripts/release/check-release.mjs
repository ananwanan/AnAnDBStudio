import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { releaseAssets, releaseTargets } from "./assets.mjs";
import { stableVersion } from "./versions.mjs";

test("package configuration agrees on product, binary, version and updater defaults", async () => {
  const config = JSON.parse(await readFile("src-tauri/tauri.conf.json", "utf8"));
  assert.equal(config.productName, "AnAnDB Studio");
  assert.equal(config.app.windows[0].title, config.productName);
  assert.equal(config.identifier, "cc.ananwanan.anandb");
  assert.equal(config.mainBinaryName, "anandb");
  assert.equal(config.version, "../package.json");
  assert.match(stableVersion(), /^\d+\.\d+\.\d+$/);
  assert.equal(config.bundle.createUpdaterArtifacts, false);
  assert.equal(config.plugins?.updater, undefined);
});

async function manifestFixture(context) {
  const parent = await mkdtemp(join(tmpdir(), "anandb-manifest-test-"));
  context.after(() => rm(parent, { recursive: true, force: true }));
  const input = join(parent, "packages");
  const output = join(parent, "manifest");
  await mkdir(input);
  const version = stableVersion();
  const env = { ...process.env, RELEASE_TAG: `v${version}`, GITHUB_REPOSITORY: "ananwanan/AnAnDBStudio" };
  const run = () => spawnSync(process.execPath, ["scripts/release/make-manifest.mjs", input, output], {
    env, encoding: "utf8",
  });
  const updateFiles = [];
  const files = [];
  async function populate({ badSignature = false } = {}) {
    for (const [target, spec] of Object.entries(releaseTargets)) {
      const directory = join(input, `anandb-packages-${target}`);
      await mkdir(directory);
      const checksums = [];
      async function write(name, content) {
        files.push(join(directory, name));
        await writeFile(join(directory, name), content);
        checksums.push(`${createHash("sha256").update(content).digest("hex")}  ${name}`);
      }
      for (const asset of releaseAssets(version, spec)) {
        await write(asset.name, asset.name);
        if (asset.updatable) {
          updateFiles.push(asset);
          // Structural fixture only. Verification of the signed bytes is performed by Tauri.
          const signature = Buffer.from(`untrusted comment: test\ntrusted comment: test\tversion:${version}`).toString("base64");
          await write(`${asset.name}.sig`, badSignature ? "invalid signature" : signature);
        }
      }
      await writeFile(join(directory, `SHA256SUMS-${spec.platform}.txt`), `${checksums.join("\n")}\n`);
    }
  }
  return { files, output, populate, run, updateFiles };
}

test("manifest assembly verifies each platform package and publishes exact checksums", async (context) => {
  const fixture = await manifestFixture(context);
  assert.match(fixture.run().stderr, /Incomplete signed release target coverage/);
  await fixture.populate();
  const processResult = fixture.run();
  assert.equal(processResult.status, 0, processResult.stderr);
  const manifest = JSON.parse(await readFile(join(fixture.output, "latest.json"), "utf8"));
  const hashes = (await readFile(join(fixture.output, "SHA256SUMS.txt"), "utf8")).trim().split("\n");
  assert.deepEqual(Object.keys(manifest.platforms).sort(), fixture.updateFiles.map(asset => asset.key).sort());
  assert.equal(hashes.length, fixture.files.length + 1);
  assert.ok(hashes.some(line => line.endsWith("  latest.json")));

  await writeFile(fixture.files[0], "tampered installer");
  assert.match(fixture.run().stderr, /Package checksum mismatch/);
  await rm(fixture.files[0]);
  assert.match(fixture.run().stderr, /Incomplete release assets/);
});

test("manifest assembly rejects an invalid signature despite matching file hashes", async (context) => {
  const fixture = await manifestFixture(context);
  await fixture.populate({ badSignature: true });
  assert.match(fixture.run().stderr, /Missing version-bound signature/);
});
