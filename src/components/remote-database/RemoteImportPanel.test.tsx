// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { applyRemoteImport, previewRemoteImport } from "@/services/remote-import";
import { RemoteImportPanel } from "./RemoteImportPanel";

vi.mock("@/services/remote-import", () => ({
  applyRemoteImport: vi.fn(),
  previewRemoteImport: vi.fn(),
}));

afterEach(cleanup);

it("reviews one native JSON Lines selection and waits for confirmation before writing", async () => {
  vi.mocked(previewRemoteImport).mockResolvedValueOnce({
    id: "aabbccdd-11aa-22aa-33aa-eeddccbbaa11",
    name: "orders.jsonl",
    columns: ["customer", "id"],
    rows: 2,
  });
  vi.mocked(applyRemoteImport).mockResolvedValueOnce(2);
  const refreshed = vi.fn();
  const { container } = render(<RemoteImportPanel id="remote-1" panelId="table-1"
    namespace="sales" table="orders" onImported={refreshed} />);
  const details = container.querySelector("details");
  if (details) details.open = true;

  fireEvent.click(screen.getByRole("button", { name: "选择并预览文件" }));
  await screen.findByText("orders.jsonl · 2 行");
  expect(previewRemoteImport).toHaveBeenCalledWith("remote-1", "sales", "orders");
  const submit = screen.getByRole("button", { name: "导入" });
  expect(submit).toHaveProperty("disabled", true);
  expect(applyRemoteImport).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("checkbox"));
  fireEvent.click(submit);
  await waitFor(() => expect(refreshed).toHaveBeenCalledOnce());
  expect(applyRemoteImport).toHaveBeenCalledWith("remote-1", "aabbccdd-11aa-22aa-33aa-eeddccbbaa11", true);
  expect(screen.getByText("已导入 2 行。")).toBeTruthy();
});
