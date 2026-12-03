// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { IDockviewPanelProps } from "dockview-react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SchemaDesignerPanel } from "./SchemaDesignerPanel";
import { commitSchemaChange, planSchemaChange } from "@/services/sqlite-schema-change";
import { refreshSqliteSchema } from "@/stores/sqlite-workspace";

vi.mock("@/services/sqlite-schema-change", () => ({
  cancelSchemaChange: vi.fn(), commitSchemaChange: vi.fn(), planSchemaChange: vi.fn(),
}));
vi.mock("@/stores/sqlite-workspace", () => ({
  refreshSqliteSchema: vi.fn(),
  useSqliteWorkspace: () => ({
    connections: [{ id: "sqlite-1", readOnly: false }],
    schemas: { "sqlite-1": { status: "ready", snapshot: {
      schemaVersion: 3,
      objects: [{ name: "products", kind: "table", ddl: "CREATE TABLE products (id INTEGER)", columns: [] }],
    } } },
  }),
}));

const params = { connectionId: "sqlite-1", target: { kind: "table", name: "products" } } as const;
const props = { api: { id: "designer" }, params } as IDockviewPanelProps<typeof params>;
const plan = {
  schemaVersion: 3,
  sql: ['ALTER TABLE main."products" RENAME TO "items";'],
  affectedObjects: ["products", "items"],
  warnings: [],
  destructive: false,
  requiresBackup: false,
  definitionBefore: null,
  definitionAfter: null,
};

beforeEach(() => vi.resetAllMocks());
afterEach(cleanup);

it("applies only the previewed change after confirmation and refreshes schema", async () => {
  vi.mocked(planSchemaChange).mockResolvedValueOnce(plan);
  vi.mocked(commitSchemaChange).mockResolvedValueOnce(plan);
  render(<SchemaDesignerPanel {...props} />);
  fireEvent.change(screen.getByRole("textbox", { name: "名称" }), { target: { value: "items" } });
  fireEvent.click(screen.getByRole("button", { name: "预览变更" }));
  const confirm = await screen.findByRole("button", { name: "确认应用" });
  expect(commitSchemaChange).not.toHaveBeenCalled();
  fireEvent.click(confirm);
  await waitFor(() => expect(refreshSqliteSchema).toHaveBeenCalledWith("sqlite-1"));
  expect(commitSchemaChange).toHaveBeenCalledWith(
    "sqlite-1", expect.any(String), { kind: "renameTable", table: "products", name: "items" }, 3, expect.any(Function),
  );
});

it("keeps the draft and requires review when the schema changed before preview", async () => {
  vi.mocked(planSchemaChange).mockResolvedValueOnce({ ...plan, schemaVersion: 5 });
  render(<SchemaDesignerPanel {...props} />);
  const name = screen.getByRole("textbox", { name: "名称" });
  fireEvent.change(name, { target: { value: "items" } });
  fireEvent.click(screen.getByRole("button", { name: "预览变更" }));
  expect(await screen.findByRole("alert")).toHaveProperty("textContent", "数据库结构已变更。刷新结构后重置草稿，再重新预览。");
  expect(name).toHaveProperty("value", "items");
  expect(screen.queryByRole("button", { name: "确认应用" })).toBeNull();
});
