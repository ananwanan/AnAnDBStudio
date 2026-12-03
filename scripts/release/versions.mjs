import { readFileSync } from "node:fs";

export function stableVersion() {
  const { version } = JSON.parse(readFileSync("package.json", "utf8"));
  const cargo = readFileSync("src-tauri/Cargo.toml", "utf8");
  const cargoVersion = /^version = "([^"]+)"$/m.exec(cargo)?.[1];
  if (typeof version !== "string" ||
      !/^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$/.test(version) ||
      cargoVersion !== version) {
    throw new Error("A stable version must match in package.json and src-tauri/Cargo.toml");
  }
  return version;
}
