// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import type { IDockviewPanelProps } from "dockview-react";
import { afterEach, expect, it, vi } from "vitest";

import { CreateTablePanel } from "./CreateTablePanel";
import { refreshSqliteSchema } from "@/stores/sqlite-workspace";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/stores/sqlite-workspace", () => ({
  useSqliteWorkspace: () => ({
    connections: [{ id: "sqlite-1", readOnly: false }],
    schemas: { "sqlite-1": { status: "ready", snapshot: { schemaVersion: 7 } } },
  }),
  refreshSqliteSchema: vi.fn(),
}));

afterEach(cleanup);

it("creates only after preview and confirmation, using the reviewed draft and version", async () => {
  const plan = { sql: 'CREATE TABLE main."客户" ("id" INTEGER);', affectedObject: "客户" };
  vi.mocked(invoke).mockResolvedValueOnce(plan).mockResolvedValueOnce(plan);
  const props = { api: { id: "draft" }, params: { connectionId: "sqlite-1" } };
  render(<CreateTablePanel {...props as IDockviewPanelProps<{ connectionId?: string }>} />);
  fireEvent.change(screen.getByRole("textbox", { name: "表名" }), { target: { value: "客户" } });
  fireEvent.change(screen.getByRole("textbox", { name: "字段 1 名称" }), { target: { value: "id" } });

  expect(screen.queryByRole("button", { name: "确认创建表" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "预览 SQL" }));
  const confirm = await screen.findByRole("button", { name: "确认创建表" });
  const calls = vi.mocked(invoke).mock.calls;
  expect(calls).toHaveLength(1);
  expect(calls[0][0]).toBe("plan_sqlite_create_table");
  expect(screen.getByText(plan.sql)).toBeTruthy();
  fireEvent.click(confirm);

  await waitFor(() => expect(refreshSqliteSchema).toHaveBeenCalledWith("sqlite-1"));
  expect(calls[1]).toEqual([
    "create_sqlite_table",
    { id: "sqlite-1", expectedVersion: 7, ...calls[0][1] },
  ]);
  expect(screen.getByText("已创建表 客户。")).toBeTruthy();
});
