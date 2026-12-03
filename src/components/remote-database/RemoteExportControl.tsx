import { useState } from "react";
import { Button } from "@/components/ui/button";
import { exportRemoteResult } from "@/services/remote-export";
import type { RemoteExportFormat } from "@/services/remote-protocol";

const formats: readonly { id: RemoteExportFormat; label: string }[] = [
  { id: "csv", label: "CSV" },
  { id: "tsv", label: "TSV" },
  { id: "json", label: "JSON" },
  { id: "jsonLines", label: "JSON Lines" },
];

export function RemoteExportControl({ id, job, statement }: {
  id: string;
  job: string;
  statement: number;
}) {
  const [format, setFormat] = useState<RemoteExportFormat>("csv");
  const [safe, setSafe] = useState(true);
  const [pending, setPending] = useState(false);
  const [saved, setSaved] = useState<number>();
  const [error, setError] = useState("");
  const delimited = format === "csv" || format === "tsv";

  async function save() {
    setPending(true);
    setSaved(undefined);
    setError("");
    try {
      const rows = await exportRemoteResult(id, job, statement, format, delimited && safe);
      if (rows !== null) setSaved(rows);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法导出查询结果。");
    } finally {
      setPending(false);
    }
  }

  return <fieldset className="flex flex-wrap items-center gap-2" disabled={pending} aria-label="导出查询结果">
    <select aria-label="导出格式" className="rounded border bg-background" value={format}
      onChange={event => {
        const selected = formats.find(item => item.id === event.target.value);
        if (selected) setFormat(selected.id);
      }}>
      {formats.map(item => <option key={item.id} value={item.id}>{item.label}</option>)}
    </select>
    {delimited && <label className="flex items-center gap-1">
      <input type="checkbox" checked={safe} onChange={event => setSafe(event.target.checked)} />
      电子表格公式防护
    </label>}
    <Button type="button" size="xs" variant="outline" onClick={() => void save()}>
      {pending ? "正在导出…" : "导出结果"}
    </Button>
    {saved !== undefined && <span role="status">已导出 {saved} 行</span>}
    {error && <span role="alert" className="text-destructive">{error}</span>}
  </fieldset>;
}
