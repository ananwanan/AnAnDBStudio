import { useSyncExternalStore } from "react";

import { refreshConnectionTables } from "@/lib/edit-lifecycle";
import { listTools } from "@/services/sqlite-tools";
import type { ToolTask } from "@/services/tool-protocol";
import { refreshSqliteSchema } from "./sqlite-workspace";

const ACTIVE = new Set<ToolTask["status"]>(["queued", "running"]);
const REFRESH = new Set<ToolTask["kind"]>(["restore", "importRecords", "importSql"]);
const listeners = new Set<() => void>();
const watched = new Set<string>();
const reported = new Set<string>();
let snapshot: { tasks: ToolTask[]; error: string } = { tasks: [], error: "" };
let inFlight = false;
let timer: ReturnType<typeof setTimeout> | undefined;

export function taskActive(task: ToolTask) {
  return ACTIVE.has(task.status);
}

function publish(next: typeof snapshot) {
  snapshot = next;
  listeners.forEach(listener => listener());
}

async function refresh() {
  if (inFlight) return;
  clearTimeout(timer);
  inFlight = true;
  const alreadyRegistered = [...watched];
  try {
    const tasks = await listTools();
    const activeIds = new Set(tasks.filter(taskActive).map(task => task.id));
    for (const id of alreadyRegistered) {
      if (!activeIds.has(id)) watched.delete(id);
    }
    for (const id of reported) {
      if (!tasks.some(task => task.id === id)) reported.delete(id);
    }
    publish({ tasks, error: "" });
    for (const task of tasks) {
      if (!REFRESH.has(task.kind) || task.status !== "completed" || reported.has(task.id)) continue;
      reported.add(task.id);
      void refreshSqliteSchema(task.connectionId);
      refreshConnectionTables(task.connectionId, "");
    }
  } catch (error) {
    publish({ tasks: snapshot.tasks, error: error instanceof Error ? error.message : "无法读取 SQLite 后台任务" });
  } finally {
    inFlight = false;
    if (watched.size || snapshot.tasks.some(taskActive) || (snapshot.error && listeners.size)) {
      timer = setTimeout(() => void refresh(), 600);
    }
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  void refresh();
  return () => { listeners.delete(listener); };
}

export function useSqliteToolTasks() {
  return useSyncExternalStore(subscribe, () => snapshot, () => snapshot);
}

// Start IPC returns after the job is registered. Keep tracking it when its
// creating panel is closed so completed writes still refresh the workbench.
export function watchSqliteTool(id: string) {
  watched.add(id);
  void refresh();
}
