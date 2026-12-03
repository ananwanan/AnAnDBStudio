// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { IDockviewPanelProps } from "dockview-react";
import { afterEach, expect, it, vi } from "vitest";

import { ExplorerSidebar } from "@/components/workbench/ExplorerSidebar";
import { NewConnectionDialog } from "@/components/workbench/NewConnectionDialog";
import type { WorkspaceState } from "@/stores/sqlite-workspace";
import { setWorkbenchPreferences } from "@/stores/workbench-preferences";
import { SqliteToolsPanel } from "./SqliteToolsPanel";

const workspace: WorkspaceState = {
  initialized: true,
  loading: false,
  connections: [{ id: "sqlite-4", path: "/tmp/example.db", readOnly: false }],
  selectedId: "sqlite-4",
  schemas: { "sqlite-4": { status: "ready", snapshot: { schema: "main", objects: [] } } },
  error: null,
  closingIds: [],
};

vi.mock("@/stores/sqlite-workspace", () => ({
  useSqliteWorkspace: () => workspace,
  addSqliteConnection: vi.fn(),
  dismissSqliteError: vi.fn(),
  refreshSqliteSchema: vi.fn(),
  removeSqliteConnection: vi.fn(),
  selectSqliteConnection: vi.fn(),
  switchSqliteConnectionMode: vi.fn(),
}));

afterEach(() => {
  cleanup();
  setWorkbenchPreferences({ language: "zh-CN" });
  localStorage.clear();
});

it("switches SQLite controls and the Dockview title without resetting the open forms", () => {
  setWorkbenchPreferences({ language: "zh-CN" });
  const openTools = vi.fn();
  const setTitle = vi.fn();
  const panel = { api: { setTitle }, params: { connectionId: "sqlite-4" } } as unknown as
    IDockviewPanelProps<{ connectionId: string }>;
  render(<>
    <ExplorerSidebar onNewConnection={vi.fn()} onOpenTools={openTools} />
    <NewConnectionDialog onClose={vi.fn()} />
    <SqliteToolsPanel {...panel} />
  </>);

  expect(screen.getByRole("complementary", { name: "数据库资源管理器" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "导入、导出与维护" }));
  expect(openTools).toHaveBeenCalledWith("sqlite-4");
  fireEvent.change(screen.getByRole("textbox", { name: "现有数据库文件" }), { target: { value: "/tmp/example.db" } });
  fireEvent.change(screen.getByRole("spinbutton", { name: "超时（秒）" }), { target: { value: "75" } });
  expect(setTitle).toHaveBeenLastCalledWith("SQLite 工具");

  act(() => { setWorkbenchPreferences({ language: "en" }); });

  expect(screen.getByRole("complementary", { name: "Database explorer" })).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Connect to SQLite" })).toBeTruthy();
  expect(screen.getByRole("textbox", { name: "Existing database file" })).toHaveProperty("value", "/tmp/example.db");
  expect(screen.getByRole("spinbutton", { name: "Timeout (seconds)" })).toHaveProperty("value", "75");
  expect(screen.getByRole("option", { name: "Integrity check" })).toBeTruthy();
  expect(screen.getByRole("region", { name: "Background tasks" })).toBeTruthy();
  expect(setTitle).toHaveBeenLastCalledWith("SQLite tools");
});
