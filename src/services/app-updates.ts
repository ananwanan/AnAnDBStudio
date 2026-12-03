import { Channel } from "@tauri-apps/api/core";
import { invokeIpc } from "./ipc";
import type { UpdateProgress } from "./ipc-contract";

export function getAppUpdateStatus() {
  return invokeIpc("get_app_update_status");
}

export function checkAppUpdate() {
  return invokeIpc("check_app_update");
}

export function downloadAppUpdate(version: string, onProgress: (progress: UpdateProgress) => void) {
  const progress = new Channel<UpdateProgress>();
  progress.onmessage = onProgress;
  return invokeIpc("download_app_update", { version, progress });
}

export function installAppUpdate(version: string) {
  return invokeIpc("install_app_update", { version });
}
