// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { testRemoteConnection, type RemoteConnection } from "@/services/remote-database";
import { addRemoteConnection } from "@/stores/remote-workspace";
import { RemoteConnectionForm } from "./RemoteConnectionForm";

vi.mock("@/services/remote-database", () => ({ testRemoteConnection: vi.fn() }));
vi.mock("@/stores/remote-workspace", () => ({ addRemoteConnection: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("tests and opens the chosen database through the same SSH configuration", async () => {
  vi.mocked(testRemoteConnection).mockResolvedValue({
    info: { version: "Test database" },
  } as RemoteConnection);
  vi.mocked(addRemoteConnection).mockResolvedValue();
  const onClose = vi.fn();
  render(<RemoteConnectionForm pending={false} onPending={vi.fn()} onClose={onClose} />);
  fireEvent.change(screen.getByLabelText("数据库名"), { target: { value: "sample" } });
  fireEvent.change(screen.getByLabelText("用户名", { exact: true }), { target: { value: "db-user" } });
  fireEvent.click(screen.getByLabelText("通过 SSH 连接"));
  fireEvent.change(screen.getByLabelText("SSH 主机"), { target: { value: "jump.example.org" } });
  fireEvent.change(screen.getByLabelText("SSH 用户名"), { target: { value: "ssh-user" } });
  fireEvent.change(screen.getByLabelText("SSH 密码"), { target: { value: "test-fixture" } });

  fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
  await screen.findByRole("status");
  const [request, tunnel] = vi.mocked(testRemoteConnection).mock.calls[0];
  expect(request.config).toMatchObject({ host: "localhost", tls: true });
  expect(tunnel).toEqual({
    host: "jump.example.org",
    port: 22,
    username: "ssh-user",
    knownHostsToken: undefined,
    authentication: { type: "password", password: "test-fixture" },
  });
  expect(onClose).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "连接" }));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(addRemoteConnection).toHaveBeenCalledWith(request, tunnel);
});
