import { Button } from "@/components/ui/button";
import type { SqliteForeignKeyDraft, SqliteReferentialAction, SqliteTableDraft } from "@/services/ipc-contract";

const actionOptions: readonly [SqliteReferentialAction, string][] = [
  ["noAction", "NO ACTION"], ["restrict", "RESTRICT"], ["cascade", "CASCADE"],
  ["setNull", "SET NULL"], ["setDefault", "SET DEFAULT"],
];
const inputClass = "min-w-0 rounded border bg-background px-2 py-1";

export function TableConstraints({ draft, onChange }: { draft: SqliteTableDraft; onChange: (draft: SqliteTableDraft) => void }) {
  const checks = draft.checks ?? [];
  const keys = draft.foreignKeys ?? [];
  function changeKey(index: number, patch: Partial<SqliteForeignKeyDraft>) {
    onChange({ ...draft, foreignKeys: keys.map((key, position) => position === index ? { ...key, ...patch } : key) });
  }
  return <details className="space-y-2">
    <summary className="cursor-pointer font-medium">表级 CHECK 与外键</summary>
    {checks.map((check, index) => <div key={index} className="flex flex-wrap gap-2">
      <input aria-label={`表级 CHECK ${index + 1}`} className={inputClass} value={check} maxLength={4096}
        onChange={event => onChange({ ...draft, checks: checks.map((value, i) => i === index ? event.target.value : value) })} />
      <Button size="xs" variant="ghost" onClick={() => onChange({ ...draft, checks: checks.filter((_, i) => i !== index) })}>移除 CHECK</Button>
    </div>)}
    <Button size="xs" variant="outline" disabled={checks.length >= 256}
      onClick={() => onChange({ ...draft, checks: [...checks, ""] })}>添加表级 CHECK</Button>
    {keys.map((key, index) => <div key={index} className="space-y-2 rounded border p-2">
      <div className="flex flex-wrap items-center gap-2">
        <label>引用表 <input className={inputClass} value={key.targetTable} maxLength={1024}
          onChange={event => changeKey(index, { targetTable: event.target.value })} /></label>
        <label><input type="checkbox" checked={key.targetColumns.length === 0}
          onChange={event => changeKey(index, { targetColumns: event.target.checked ? [] : key.columns.map(() => "") })} /> 引用主键</label>
        <Button size="xs" variant="ghost" onClick={() => onChange({ ...draft, foreignKeys: keys.filter((_, position) => position !== index) })}>移除外键</Button>
      </div>
      {key.columns.map((column, position) => <div key={position} className="flex flex-wrap items-center gap-2">
        <select aria-label="本地列" className={inputClass} value={column}
          onChange={event => changeKey(index, { columns: key.columns.map((value, i) => i === position ? Number(event.target.value) : value) })}>
          <option value={-1}>选择字段</option>
          {draft.columns.map((field, i) => <option key={i} value={i}>{field.name || `字段 ${i + 1}`}</option>)}
        </select>
        {key.targetColumns.length > 0 && <input aria-label="引用列" className={inputClass} maxLength={1024}
          value={key.targetColumns[position]} onChange={event => changeKey(index, {
            targetColumns: key.targetColumns.map((value, i) => i === position ? event.target.value : value),
          })} />}
        <Button size="xs" variant="ghost" disabled={key.columns.length <= 1} onClick={() => changeKey(index, {
          columns: key.columns.filter((_, i) => i !== position),
          targetColumns: key.targetColumns.filter((_, i) => i !== position),
        })}>移除列对</Button>
      </div>)}
      <div className="flex flex-wrap items-center gap-2">
        <Button size="xs" variant="outline" disabled={key.columns.length >= draft.columns.length} onClick={() => changeKey(index, {
          columns: [...key.columns, -1],
          targetColumns: key.targetColumns.length ? [...key.targetColumns, ""] : [],
        })}>添加列对</Button>
        {(["onUpdate", "onDelete"] as const).map(action => <label key={action}>
          {action === "onUpdate" ? "ON UPDATE " : "ON DELETE "}
          <select className={inputClass} value={key[action]}
            onChange={event => changeKey(index, { [action]: event.target.value as SqliteReferentialAction })}>
            {actionOptions.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
        </label>)}
        <label><input type="checkbox" checked={key.deferred}
          onChange={event => changeKey(index, { deferred: event.target.checked })} /> 延迟检查</label>
      </div>
    </div>)}
    <Button size="xs" variant="outline" disabled={keys.length >= 256} onClick={() => onChange({
      ...draft, foreignKeys: [...keys, { columns: [-1], targetTable: "", targetColumns: [], onUpdate: "noAction", onDelete: "noAction", deferred: false }],
    })}>添加外键</Button>
  </details>;
}
