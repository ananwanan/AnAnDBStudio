// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { AboutButton } from "./AboutButton";
import { getAppInfo } from "@/services/app-info";
import { checkAppUpdate, downloadAppUpdate, getAppUpdateStatus, installAppUpdate } from "@/services/app-updates";
import { protectEdits } from "@/lib/edit-lifecycle";

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true }));
vi.mock("@/services/app-info", () => ({ getAppInfo: vi.fn() }));
vi.mock("@/services/app-updates", () => ({
  getAppUpdateStatus: vi.fn(),
  checkAppUpdate: vi.fn(),
  downloadAppUpdate: vi.fn(),
  installAppUpdate: vi.fn(),
}));
vi.mock("@/lib/edit-lifecycle", async (importOriginal) => ({
  ...await importOriginal<typeof import("@/lib/edit-lifecycle")>(),
  protectEdits: vi.fn(),
}));

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(getAppInfo).mockResolvedValue({ appName: "AnAnDB Studio", version: "0.1.0", protocolVersion: 1 });
});
afterEach(cleanup);

function openAbout() {
  render(<AboutButton />);
  fireEvent.click(screen.getByRole("button", { name: "关于" }));
}

describe("About and updates", () => {
  it("displays the desktop version when updating is disabled", async () => {
    vi.mocked(getAppUpdateStatus).mockResolvedValue({ enabled: false, channel: "stable" });
    openAbout();
    expect(await screen.findByText("版本 0.1.0")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "检查更新" })).toBeNull();
    expect(checkAppUpdate).not.toHaveBeenCalled();
  });

  it("downloads on request and respects the edit guard before applying an update", async () => {
    vi.mocked(getAppUpdateStatus).mockResolvedValue({ enabled: true, channel: "stable" });
    vi.mocked(checkAppUpdate).mockResolvedValue({ version: "1.0.0", notes: null });
    vi.mocked(downloadAppUpdate).mockResolvedValue(undefined);
    vi.mocked(installAppUpdate).mockResolvedValue(undefined);
    vi.mocked(protectEdits).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    openAbout();
    const check = await screen.findByRole("button", { name: "检查更新" });
    fireEvent.click(check);
    const download = await screen.findByRole("button", { name: "下载更新" });
    expect(installAppUpdate).not.toHaveBeenCalled();
    fireEvent.click(download);
    const install = await screen.findByRole("button", { name: "安装并重新启动" });
    fireEvent.click(install);
    await waitFor(() => expect(protectEdits).toHaveBeenCalledTimes(1));
    expect(installAppUpdate).not.toHaveBeenCalled();
    fireEvent.click(install);
    await waitFor(() => expect(installAppUpdate).toHaveBeenCalledWith("1.0.0"));
  });
});
