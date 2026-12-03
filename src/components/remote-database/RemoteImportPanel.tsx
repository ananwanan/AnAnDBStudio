import { useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { registerEditGuard } from "@/lib/edit-lifecycle";
import { applyRemoteImport, previewRemoteImport } from "@/services/remote-import";
import type { RemoteImportPreview } from "@/services/remote-import-protocol";

export function RemoteImportPanel({ id, panelId, namespace, table, onImported }: {
  id: string;
  panelId: string;
  namespace: string;
  table: string;
  onImported: () => void;
}) {
  const [preview, setPreview] = useState<RemoteImportPreview | null>(null);
  const [pending, setPending] = useState(false);
  const [applying, setApplying] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const [error, setError] = useState("");
  const [inserted, setInserted] = useState<number>();

  useEffect(() => registerEditGuard({
    id: `${panelId}-import`,
    connectionId: id,
    table,
    summary: () => null,
    saving: () => applying,
    canSave: () => false,
    save: async () => false,
    discard: () => {},
  }), [applying, id, panelId, table]);

  async function choose() {
    setError("");
    setConfirmed(false);
    setInserted(undefined);
    setPending(true);
    try {
      const result = await previewRemoteImport(id, namespace, table);
      if (result) setPreview(result);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法预览 JSON Lines 文件");
    } finally {
      setPending(false);
    }
  }

  async function submit() {
    if (!preview || !confirmed) return;
    setError("");
    setApplying(true);
    setPreview(null);
    setConfirmed(false);
    try {
      setInserted(await applyRemoteImport(id, preview.id, true));
      onImported();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "JSON Lines 导入失败");
    } finally {
      setApplying(false);
    }
  }

  return (
    <details className="shrink-0 border-y px-2 py-1">
      <summary className="cursor-pointer">导入 JSON Lines</summary>
      <div className="space-y-2 py-2">
        <p className="text-xs text-muted-foreground">每行一个以字段名为键的 JSON 对象。最多 64 行、1 MiB，全部写入同一事务。</p>
        <Button type="button" variant="outline" size="xs" disabled={pending || applying}
          onClick={() => void choose()}>选择并预览文件</Button>
        {preview && <div className="space-y-2">
          <p className="break-words">{preview.name} · {preview.rows} 行</p>
          <p className="max-h-20 overflow-y-auto break-words text-xs">{preview.columns.join("、")}</p>
          <label className="block"><input type="checkbox" checked={confirmed} disabled={pending || applying}
            onChange={event => setConfirmed(event.target.checked)} /> 确认将这些行写入 {namespace}.{table}</label>
          <Button type="button" size="xs" disabled={!confirmed || pending || applying}
            onClick={() => void submit()}>导入</Button>
        </div>}
        {applying && <p role="status">正在导入…</p>}
        {inserted !== undefined && <p role="status">已导入 {inserted} 行。</p>}
        {error && <p role="alert" className="text-destructive">{error}</p>}
      </div>
    </details>
  );
}
