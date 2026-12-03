import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { EditModal } from "@/components/data-browser/EditModal";
import { Button } from "@/components/ui/button";
import { protectEdits } from "@/lib/edit-lifecycle";
import { getAppInfo } from "@/services/app-info";
import { checkAppUpdate, downloadAppUpdate, getAppUpdateStatus, installAppUpdate } from "@/services/app-updates";
import type { AppInfo, AvailableUpdate, UpdateProgress, UpdateStatus } from "@/services/ipc-contract";

type UpdatePhase = "idle" | "checking" | "available" | "downloading" | "ready" | "installing";

function AboutDialog({ close }: { close: () => void }) {
  const [info, setInfo] = useState<AppInfo>();
  const [status, setStatus] = useState<UpdateStatus>();
  const [phase, setPhase] = useState<UpdatePhase>("idle");
  const [update, setUpdate] = useState<AvailableUpdate>();
  const [progress, setProgress] = useState<UpdateProgress>();
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const active = phase === "checking" || phase === "downloading" || phase === "installing";

  useEffect(() => {
    let cancelled = false;
    if (isTauri()) {
      void Promise.all([getAppInfo(), getAppUpdateStatus()]).then(([app, updater]) => {
        if (cancelled) return;
        setInfo(app);
        setStatus(updater);
      }).catch(() => { if (!cancelled) setError("无法读取应用版本或更新状态。"); });
    }
    return () => { cancelled = true; };
  }, []);

  async function check() {
    setPhase("checking");
    setUpdate(undefined);
    setProgress(undefined);
    setError("");
    setMessage("");
    try {
      const candidate = await checkAppUpdate();
      if (candidate) {
        setUpdate(candidate);
        setPhase("available");
      } else {
        setMessage("当前已是最新稳定版本。");
        setPhase("idle");
      }
    } catch {
      setError("无法检查更新。请确认网络连接后重试。");
      setPhase("idle");
    }
  }

  async function download(version: string) {
    setPhase("downloading");
    setError("");
    setProgress(undefined);
    try {
      await downloadAppUpdate(version, setProgress);
      setPhase("ready");
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "更新下载失败。");
      setPhase("available");
    }
  }

  async function install(version: string) {
    if (!(await protectEdits("安装前处理未提交的修改"))) return;
    setPhase("installing");
    setError("");
    try {
      await installAppUpdate(version);
      setMessage("正在重新启动应用。");
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "安装失败，请重新下载更新。");
      setPhase("available");
    }
  }

  return (
    <EditModal title="关于 AnAnDB Studio" onCancel={() => { if (!active) close(); }}>
      <div className="flex items-center gap-3 text-sm">
        <img src="/anandb-icon.png" alt="" width={48} height={48} />
        {info && <div><p>版本 {info.version}</p><p className="text-xs text-muted-foreground">IPC {info.protocolVersion}</p></div>}
      </div>
      <div className="mt-4 space-y-2 text-sm">
        {status && <p>稳定通道{status.enabled ? "" : " · 此安装未启用自动更新"}</p>}
        {update && (
          <div className="space-y-1 rounded-md border p-3">
            <p>可用更新 {update.version}</p>
            {update.notes && <p className="max-h-40 overflow-auto whitespace-pre-wrap break-words text-xs text-muted-foreground">{update.notes}</p>}
          </div>
        )}
        {phase === "checking" && <p role="status">正在检查更新…</p>}
        {phase === "downloading" && (
          <div>
            <progress aria-label="下载更新" className="w-full" value={progress?.total ? progress.downloaded : undefined} max={progress?.total ?? undefined} />
            <p role="status">正在下载更新…</p>
          </div>
        )}
        {phase === "ready" && <p role="status">已验证发布签名。安装更新后应用将重新启动。</p>}
        {phase === "installing" && <p role="status">正在安装更新…</p>}
        {message && <p role="status">{message}</p>}
        {error && <p role="alert" className="text-destructive">{error}</p>}
      </div>
      <div className="mt-4 flex flex-wrap justify-end gap-2">
        {status?.enabled && phase === "idle" && <Button size="sm" onClick={() => void check()}>检查更新</Button>}
        {update && phase === "available" && <Button size="sm" onClick={() => void download(update.version)}>下载更新</Button>}
        {update && phase === "ready" && <Button size="sm" onClick={() => void install(update.version)}>安装并重新启动</Button>}
        <Button size="sm" variant="outline" disabled={active} onClick={close}>关闭</Button>
      </div>
    </EditModal>
  );
}

export function AboutButton() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" variant="ghost" onClick={() => setOpen(true)}>关于</Button>
      {open && <AboutDialog close={() => setOpen(false)} />}
    </>
  );
}
