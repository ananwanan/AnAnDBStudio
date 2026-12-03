import type { SqliteColumnDefault } from "@/services/ipc-contract";

const options = [
  ["", "无默认值"],
  ["null", "NULL"],
  ["integer", "整数"],
  ["real", "小数"],
  ["text", "文本"],
  ["currentTimestamp", "CURRENT_TIMESTAMP"],
  ["expression", "SQL 表达式"],
] as const;

export function ColumnDefaultControl({ value, onChange }: {
  value?: SqliteColumnDefault;
  onChange: (next?: SqliteColumnDefault) => void;
}) {
  return <>
    <label className="flex items-center gap-1">默认值
      <select className="rounded border bg-background px-2 py-1" value={value?.kind ?? ""} onChange={event => {
        const kind = event.target.value;
        if (kind === "null" || kind === "currentTimestamp") onChange({ kind });
        else if (kind === "integer" || kind === "real" || kind === "text" || kind === "expression") onChange({ kind, value: "" });
        else onChange();
      }}>
        {options.map(([kind, label]) => <option key={kind} value={kind}>{label}</option>)}
      </select>
    </label>
    {value && "value" in value && <input aria-label="默认值内容" className="min-w-0 rounded border bg-background px-2 py-1"
      value={value.value} maxLength={4096} onChange={event => onChange({ kind: value.kind, value: event.target.value })} />}
  </>;
}
