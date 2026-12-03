export type HistoryMode = "disabled" | "session" | "metadata";
export interface HistoryEntry {
  sql: string;
  connectionId: string;
  status: string;
  time: string;
  elapsedMs?: number;
  statementCount?: number;
}

const MODE_KEY = "anandb.sql.history-mode.v1";
const HISTORY_KEY = "anandb.sql.history-metadata.v1";
export const HISTORY_LIMIT = 50;
const STATUSES = new Set(["completed", "failed", "cancelled", "timedOut"]);

export function initialHistoryMode(): HistoryMode {
  try {
    const mode = localStorage.getItem(MODE_KEY);
    if (mode === "disabled" || mode === "metadata") return mode;
  } catch { /* A session can still run when preference storage is unavailable. */ }
  return "session";
}

export function readHistory(mode: HistoryMode): HistoryEntry[] {
  if (mode !== "metadata") return [];
  try {
    const raw = localStorage.getItem(HISTORY_KEY);
    if (!raw || raw.length > 12_288) return [];
    const entries: unknown = JSON.parse(raw);
    if (!Array.isArray(entries) || entries.length > HISTORY_LIMIT) return [];
    return entries.flatMap<HistoryEntry>(entry => {
      if (!entry || !STATUSES.has(entry.status) || typeof entry.time !== "string" ||
        !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/.test(entry.time) ||
        !Number.isSafeInteger(entry.elapsedMs) || entry.elapsedMs < 0 ||
        !Number.isSafeInteger(entry.statementCount) || entry.statementCount < 0) return [];
      return [{ sql: "", connectionId: "", status: entry.status, time: entry.time,
        elapsedMs: entry.elapsedMs, statementCount: entry.statementCount }];
    });
  } catch { return []; }
}

export function storeHistoryMode(mode: HistoryMode) {
  try { localStorage.setItem(MODE_KEY, mode); } catch { /* Preference remains active in this session. */ }
}

export function writeHistory(mode: HistoryMode, history: readonly HistoryEntry[]) {
  try {
    if (mode !== "metadata" || !history.length) {
      localStorage.removeItem(HISTORY_KEY);
      return;
    }
    const metadata = history.slice(0, HISTORY_LIMIT).map(({ time, status, elapsedMs, statementCount }) => ({
      time, status, elapsedMs: elapsedMs ?? 0, statementCount: statementCount ?? 0,
    }));
    // SQL text and connection identifiers are deliberately absent from disk.
    localStorage.setItem(HISTORY_KEY, JSON.stringify(metadata));
  } catch { /* History remains available in memory when storage fails. */ }
}
