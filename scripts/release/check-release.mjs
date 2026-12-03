import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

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

test("manifest assembly rejects an incomplete platform set and unsigned metadata", async (context) => {
  const parent = await mkdtemp(join(tmpdir(), "anandb-manifest-test-"));
  context.after(() => rm(parent, { recursive: true, force: true }));
  const input = join(parent, "packages");
  const output = join(parent, "manifest");
  const windows = join(input, "win");
  await mkdir(windows, { recursive: true });
  const env = { ...process.env, RELEASE_TAG: `v${stableVersion()}`, GITHUB_REPOSITORY: "ananwanan/AnAnDBStudio" };
  const run = () => spawnSync(process.execPath, ["scripts/release/make-manifest.mjs", input, output], {
    env, encoding: "utf8",
  });
  assert.match(run().stderr, /Incomplete stable update coverage/);
  await writeFile(join(windows, "updates-windows-x86_64.json"), JSON.stringify([
    { key: "windows-x86_64-msi", asset: "example.msi" },
  ]));
  await writeFile(join(windows, "example.msi"), "fixture");
  await writeFile(join(windows, "example.msi.sig"), "wrong signature");
  const result = run();
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Missing version-bound signature/);
});
