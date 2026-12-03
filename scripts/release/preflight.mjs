import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { stableVersion } from "./versions.mjs";

const version = stableVersion();
const tag = `v${version}`;
if (process.env.RELEASE_TAG !== tag) {
  throw new Error(`Release tag must match the checked-in version ${tag}`);
}
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();
if (git("rev-parse", "--verify", `refs/tags/${tag}^{commit}`) !== git("rev-parse", "HEAD")) {
  throw new Error("The release tag does not point to the selected commit");
}
git("merge-base", "--is-ancestor", "HEAD", "refs/remotes/origin/main");
const config = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
if (config.version !== "../package.json" || config.bundle.createUpdaterArtifacts !== false) {
  throw new Error("Expected consistent versioning and a disabled default updater");
}
