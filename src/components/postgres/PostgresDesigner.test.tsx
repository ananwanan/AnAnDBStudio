// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { IDockviewPanelProps } from "dockview-react";

import { PostgresDesigner } from "./PostgresDesigner";
import { applyPostgresDdl, previewPostgresDdl } from "@/services/postgres-mutations";
import { notifyRemoteSchemaChanged } from "@/stores/remote-workspace";

vi.mock("@/services/postgres-mutations", () => ({ applyPostgresDdl: vi.fn(), previewPostgresDdl: vi.fn() }));
vi.mock("@/stores/remote-workspace", () => ({
  useRemoteConnections: () => [{ id: "remote-1", connected: true }],
  notifyRemoteSchemaChanged: vi.fn(),
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it("applies precisely the previewed PostgreSQL request and refreshes catalog", async () => {
  const preview = { sql: 'CREATE TABLE "public"."team" ("id" bigint)', destructive: false, warnings: [], targetIdentity: null };
  vi.mocked(previewPostgresDdl).mockResolvedValueOnce(preview);
  vi.mocked(applyPostgresDdl).mockResolvedValueOnce(preview);
  vi.spyOn(window, "confirm").mockReturnValue(true);
  const props = { api: { id: "draft" }, params: { connectionId: "remote-1" } };
  render(<PostgresDesigner {...props as IDockviewPanelProps<{ connectionId?: string }>} />);
  fireEvent.change(screen.getByRole("textbox", { name: "表名" }), { target: { value: "team" } });
  fireEvent.change(screen.getByRole("textbox", { name: "字段 1 名称" }), { target: { value: "id" } });
  fireEvent.change(screen.getByRole("combobox", { name: "类型" }), { target: { value: "bigint" } });

  expect(screen.queryByRole("button", { name: "应用迁移" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "预览 DDL" }));
  const apply = await screen.findByRole("button", { name: "应用迁移" });
  expect(screen.getByText(preview.sql)).toBeTruthy();
  fireEvent.click(apply);
  await waitFor(() => expect(notifyRemoteSchemaChanged).toHaveBeenCalledWith("remote-1"));
  expect(applyPostgresDdl).toHaveBeenCalledWith("remote-1", vi.mocked(previewPostgresDdl).mock.calls[0][1], preview);
});
