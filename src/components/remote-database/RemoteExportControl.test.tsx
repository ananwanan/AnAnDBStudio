// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { exportRemoteResult } from "@/services/remote-export";
import { RemoteExportControl } from "./RemoteExportControl";

vi.mock("@/services/remote-export", () => ({ exportRemoteResult: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("exports the selected statement with spreadsheet protection by default", async () => {
  vi.mocked(exportRemoteResult).mockResolvedValue(8);
  render(<RemoteExportControl id="remote-2" job="4" statement={1} />);
  fireEvent.click(screen.getByRole("button", { name: "导出结果" }));
  expect((await screen.findByRole("status")).textContent).toBe("已导出 8 行");
  expect(exportRemoteResult).toHaveBeenCalledWith("remote-2", "4", 1, "csv", true);
});

it("offers lossless JSON Lines and leaves no success status when the picker is cancelled", async () => {
  vi.mocked(exportRemoteResult).mockResolvedValue(null);
  render(<RemoteExportControl id="remote-2" job="4" statement={0} />);
  fireEvent.change(screen.getByLabelText("导出格式"), { target: { value: "jsonLines" } });
  expect(screen.queryByRole("checkbox")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "导出结果" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "导出结果" })).toBeTruthy());
  expect(screen.queryByRole("status")).toBeNull();
  expect(exportRemoteResult).toHaveBeenCalledWith("remote-2", "4", 0, "jsonLines", false);
});
