// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { getRemoteDefinition, type RemoteSchemaObject } from "@/services/remote-database";
import { RemoteRowEditor, mysqlWritableType } from "./RemoteRowEditor";

vi.mock("@/services/remote-database", () => ({ getRemoteDefinition: vi.fn() }));
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const table: RemoteSchemaObject = {
  namespace: "db", name: "events", kind: "table", parent: null, definition: null, foreignKeys: [],
  columns: [
    { name: "id", typeName: "bigint unsigned", nullable: false, primaryKeyPosition: 1, defaultSql: null },
    { name: "details", typeName: "text", nullable: true, primaryKeyPosition: null, defaultSql: null },
  ],
};

it("stages an edited row with its lossless original identity until explicit commit", async () => {
  const original = [{ type: "unsignedInteger", value: "18446744073709551615" }, { type: "text", value: "old" }] as const;
  vi.mocked(getRemoteDefinition).mockResolvedValue("CREATE TABLE ...");
  const save = vi.fn().mockResolvedValue({ inserted: 0, updated: 1, deleted: 0 });
  const changed = vi.fn();
  render(<RemoteRowEditor panelId="data" connection="remote-1" object={table} rows={[[...original]]} offset={0}
    columnType={mysqlWritableType} onCommitted={changed} saveChanges={save} />);

  fireEvent.click(screen.getByRole("button", { name: "修改" }));
  const mode = await screen.findByRole("combobox", { name: "details 写入模式" });
  fireEvent.change(mode, { target: { value: "null" } });
  fireEvent.click(screen.getByRole("button", { name: "暂存修改" }));
  expect(save).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "提交 1 项" }));
  await waitFor(() => expect(changed).toHaveBeenCalledOnce());
  expect(save).toHaveBeenCalledWith("remote-1", {
    namespace: "db", table: "events", expectedDefinition: "CREATE TABLE ...",
    changes: [{ kind: "update", original, values: { details: { type: "null" } } }],
  });
});
