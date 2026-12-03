import { expect, it } from "vitest";
import { decodeToolFile, decodeToolId, decodeTools } from "./tool-protocol";

const task = {
  id: "15", connectionId: "sqlite-1", kind: "dump", status: "running",
  processed: 8, total: null, unit: "rows", output: null, error: null,
};

it("accepts SQLite task snapshots and native pickers returning no file", () => {
  expect(decodeTools([task])).toEqual([task]);
  expect(decodeToolFile(null)).toBeNull();
  expect(decodeToolFile({ id: "2", name: "备份.sqlite" })).toEqual({ id: "2", name: "备份.sqlite" });
});

it("rejects out-of-range counters and responses beyond the history capacity", () => {
  expect(() => decodeTools([{ ...task, processed: Number.MAX_SAFE_INTEGER + 1 }])).toThrow();
  expect(() => decodeTools(Array(41).fill(task))).toThrow();
  expect(() => decodeToolId("15x")).toThrow();
});
