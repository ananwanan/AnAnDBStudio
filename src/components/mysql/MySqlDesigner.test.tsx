// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { getRemoteDefinition, type RemoteSchemaObject } from "@/services/remote-database";
import { applyMySqlDdl, planMySqlDdl, type MySqlDdlPlan } from "@/services/mysql-mutations";
import { MySqlDesigner } from "./MySqlDesigner";

vi.mock("@/services/remote-database", () => ({ getRemoteDefinition: vi.fn() }));
vi.mock("@/services/mysql-mutations", () => ({ applyMySqlDdl: vi.fn(), planMySqlDdl: vi.fn() }));
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const target: RemoteSchemaObject = {
  namespace: "db", name: "events", kind: "table", parent: null, definition: null,
  columns: [], foreignKeys: [],
};

it("applies the reviewed MySQL DDL request only after explicit confirmation", async () => {
  const sql = "DROP TABLE `db`.`events`";
  const plan: MySqlDdlPlan = { sql, affectedObject: target.name, risk: "dataLoss", implicitlyCommits: true, recovery: "Restore a backup" };
  const request = { namespace: "db", name: "events", expectedDefinition: "CREATE TABLE ...", change: { kind: "dropTable" } };
  vi.mocked(getRemoteDefinition).mockResolvedValue("CREATE TABLE ...");
  vi.mocked(planMySqlDdl).mockResolvedValue(plan);
  vi.mocked(applyMySqlDdl).mockResolvedValue(plan);
  const applied = vi.fn();
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  render(<MySqlDesigner connection="remote-1" target={{ kind: "object", namespace: "db", object: target }}
    onApplied={applied} onClose={() => {}} />);
  fireEvent.change(screen.getByRole("combobox", { name: "操作" }), { target: { value: "dropTable" } });
  fireEvent.click(screen.getByRole("button", { name: "预览 DDL" }));
  await screen.findByText(sql);
  expect(planMySqlDdl).toHaveBeenCalledWith("remote-1", request);
  fireEvent.click(screen.getByRole("button", { name: "确认执行" }));
  expect(applyMySqlDdl).not.toHaveBeenCalled();
  confirm.mockReturnValue(true);
  fireEvent.click(screen.getByRole("button", { name: "确认执行" }));
  await waitFor(() => expect(applied).toHaveBeenCalledOnce());
  expect(applyMySqlDdl).toHaveBeenCalledWith("remote-1", request);
});
