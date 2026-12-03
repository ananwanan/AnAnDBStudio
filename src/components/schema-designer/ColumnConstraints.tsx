import type { SqliteColumnDefinition } from "@/services/ipc-contract";
import { ColumnDefaultControl } from "./ColumnDefaultControl";

export function ColumnConstraints({ column, onChange, adding }: {
  column: SqliteColumnDefinition;
  onChange: (patch: Partial<SqliteColumnDefinition>) => void;
  adding?: boolean;
}) {
  return <>
    {!column.generated && <ColumnDefaultControl value={column.default} onChange={value => onChange({ default: value })} />}
    <label className="flex items-center gap-1">排序规则
      <select className="rounded border bg-background px-2 py-1" value={column.collation ?? ""} onChange={event => {
        const value = event.target.value;
        onChange({ collation: value === "binary" || value === "nocase" || value === "rtrim" ? value : undefined });
      }}>
        <option value="">SQLite 默认</option>
        <option value="binary">BINARY</option>
        <option value="nocase">NOCASE</option>
        <option value="rtrim">RTRIM</option>
      </select>
    </label>
    <input aria-label="字段 CHECK 表达式" placeholder="CHECK 表达式"
      className="rounded border bg-background px-2 py-1" maxLength={4096} value={column.check ?? ""}
      onChange={event => onChange({ check: event.target.value || undefined })} />
    <label className="flex items-center gap-1">生成列
      <select className="rounded border bg-background px-2 py-1"
        value={column.generated ? column.generated.stored ? "stored" : "virtual" : ""}
        onChange={event => onChange({ default: undefined, generated: event.target.value
          ? { expression: column.generated?.expression ?? "", stored: event.target.value === "stored" } : undefined })}>
        <option value="">普通列</option>
        <option value="virtual">VIRTUAL</option>
        {!adding && <option value="stored">STORED</option>}
      </select>
    </label>
    {column.generated && <input aria-label="生成列表达式" placeholder="生成列表达式"
      className="rounded border bg-background px-2 py-1" maxLength={4096} value={column.generated.expression}
      onChange={event => onChange({ generated: { expression: event.target.value, stored: column.generated?.stored ?? false } })} />}
  </>;
}
