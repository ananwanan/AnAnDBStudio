// @vitest-environment jsdom
import { afterEach, expect, it } from "vitest";

import { initialHistoryMode, readHistory, storeHistoryMode, writeHistory } from "./query-history";

afterEach(() => localStorage.clear());

it("persists execution summaries without SQL literals or connection identifiers", () => {
  storeHistoryMode("metadata");
  writeHistory("metadata", [{
    sql: "SELECT 'private-value'",
    connectionId: "sensitive-connection",
    status: "completed",
    time: "2026-12-03T07:30:00.000Z",
    elapsedMs: 27,
    statementCount: 1,
  }]);
  expect(initialHistoryMode()).toBe("metadata");
  const raw = Object.values(localStorage).join("");
  expect(raw).not.toContain("private-value");
  expect(raw).not.toContain("sensitive-connection");
  expect(readHistory("metadata")).toMatchObject([{ sql: "", connectionId: "", elapsedMs: 27 }]);
  writeHistory("disabled", []);
  expect(readHistory("metadata")).toEqual([]);
});
