import { useEffect, useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { registerEditGuard } from "@/lib/edit-lifecycle";
import { getRemoteDefinition, type RemoteSchemaColumn, type RemoteSchemaObject, type RemoteValue } from "@/services/remote-database";
import type { MySqlEditRequest, MySqlEditSummary, MySqlRowChange } from "@/services/mysql-mutation-protocol";

type WritableType = Exclude<RemoteValue["type"], "null" | "opaque">;
type Mode = "omit" | "null" | "value";
type Operation = "insert" | "update" | "delete";
interface Field { mode: Mode; text: string }

interface Props {
  panelId: string;
  connection: string;
  object: RemoteSchemaObject;
  rows: RemoteValue[][];
  offset: number;
  blocked?: boolean;
  columnType: (column: RemoteSchemaColumn) => WritableType | undefined;
  saveChanges: (connection: string, request: MySqlEditRequest) => Promise<MySqlEditSummary>;
  onCommitted: () => void;
}

const controls = "rounded border bg-background p-1";
const labels: Record<Operation, string> = { insert: "新增", update: "修改", delete: "删除" };

export function mysqlWritableType(column: RemoteSchemaColumn): WritableType | undefined {
  const kind = column.typeName.toLowerCase().split(/[ (]/, 1)[0];
  if (kind === "tinyint" && column.typeName.startsWith("tinyint(1)")) return "boolean";
  if (["tinyint", "smallint", "mediumint", "int", "bigint", "year"].includes(kind)) {
    return column.typeName.includes("unsigned") ? "unsignedInteger" : "integer";
  }
  if (kind === "decimal") return "decimal";
  if (kind === "double" || kind === "float") return "real";
  if (["bit", "binary", "varbinary", "tinyblob", "blob", "mediumblob", "longblob"].includes(kind)) return "binary";
  if (["char", "varchar", "tinytext", "text", "mediumtext", "longtext"].includes(kind)) return "text";
  if (["enum", "set", "json", "date", "time", "datetime", "timestamp"].includes(kind)) return "engineText";
  return undefined;
}

function encodeValue(value: string, type: WritableType): RemoteValue {
  const integer = /^-?\d+$/;
  if (type === "boolean") return { type, value: value === "true" };
  if ((type === "integer" && !integer.test(value)) ||
    (type === "unsignedInteger" && !/^\d+$/.test(value)) ||
    (type === "decimal" && !/^-?\d+(\.\d+)?$/.test(value)) ||
    (type === "real" && (value.trim() === "" || !Number.isFinite(Number(value)))) ||
    (type === "binary" && !/^(?:[0-9a-f]{2})*$/i.test(value))) {
    throw new Error("输入值与此字段类型不匹配。");
  }
  return { type, value };
}

export function RemoteRowEditor({ panelId, connection, object, rows, offset, blocked, columnType, saveChanges, onCommitted }: Props) {
  const [definition, setDefinition] = useState<string>();
  const [form, setForm] = useState<{ operation: Operation; original: RemoteValue[]; fields: Field[] }>();
  const [rowIndex, setRowIndex] = useState(0);
  const [changes, setChanges] = useState<MySqlRowChange[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const dirty = !!form || changes.length > 0;

  function reset() {
    setChanges([]);
    setForm(undefined);
    setDefinition(undefined);
    setError("");
  }

  useEffect(() => registerEditGuard({
    id: panelId, connectionId: connection, table: object.name,
    summary: () => dirty ? "存在未保存的行修改" : null,
    saving: () => busy,
    canSave: () => false,
    save: async () => false,
    discard: reset,
  }), [panelId, connection, object.name, dirty, busy]);

  async function openOperation(operation: Operation) {
    const original = operation === "insert" ? [] : rows[rowIndex];
    if (!original || busy || form || blocked) return;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const schema = definition ?? await getRemoteDefinition(connection, object);
      if (schema === null) throw new Error("无法读取当前表定义。");
      setDefinition(schema);
      if (operation === "delete") {
        setChanges(previous => [...previous, { kind: "delete", original }]);
        return;
      }
      const fields = object.columns.map((_, index): Field => {
        const value = original[index];
        return { mode: "omit", text: !value || value.type === "null" ? "" : String(value.value) };
      });
      setForm({ operation, original, fields });
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法打开行修改。");
    } finally {
      setBusy(false);
    }
  }

  function stage(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (blocked || !form || form.operation === "delete") return;
    try {
      const entries = form.fields.flatMap((field, index): [string, RemoteValue][] => {
        if (field.mode === "omit") return [];
        const column = object.columns[index];
        if (field.mode === "null") return [[column.name, { type: "null" }]];
        const type = columnType(column);
        if (!type) throw new Error("此字段类型仅支持读取。");
        return [[column.name, encodeValue(field.text, type)]];
      });
      const values = Object.fromEntries(entries);
      if (form.operation === "update" && entries.length === 0) throw new Error("选择至少一个要修改的字段。");
      const change: MySqlRowChange = form.operation === "insert" ? { kind: "insert", values } :
        { kind: "update", original: form.original, values };
      setChanges(previous => [...previous, change]);
      setForm(undefined);
      setError("");
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法记录修改。");
    }
  }

  async function commit() {
    if (!definition || !changes.length || busy || form || blocked) return;
    const deletes = changes.filter(change => change.kind === "delete").length;
    if (deletes && !window.confirm(`将删除 ${deletes} 行。确认提交？`)) return;
    setBusy(true);
    setError("");
    try {
      const result = await saveChanges(connection, {
        namespace: object.namespace, table: object.name, expectedDefinition: definition, changes,
      });
      reset();
      setNotice(`已提交。新增 ${result.inserted}，修改 ${result.updated}，删除 ${result.deleted}。`);
      onCommitted();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "未能确认事务结果，请刷新后核对。");
    } finally {
      setBusy(false);
    }
  }

  function changeField(index: number, update: Partial<Field>) {
    setForm(previous => previous && { ...previous, fields: previous.fields.map((field, position) =>
      index === position ? { ...field, ...update } : field) });
  }

  return <section aria-label="行修改" className="max-h-[45vh] shrink-0 space-y-2 overflow-auto border-y p-2">
    {blocked && <p role="status">当前表结构已变更或连接不可用。未提交的修改已保留，请核对后关闭并重新打开表。</p>}
    <div className="flex flex-wrap items-end gap-2">
      <label>当前页行号 <select className={controls} value={rowIndex} onChange={event => setRowIndex(Number(event.target.value))}
        disabled={busy || !!form || rows.length === 0}>
        {rows.map((_, index) => <option key={index} value={index}>{offset + index + 1}</option>)}
      </select></label>
      {(["insert", "update", "delete"] as const).map(operation =>
        <Button key={operation} type="button" size="xs" variant="outline"
          disabled={busy || blocked || !!form || changes.length >= 64 || (operation !== "insert" && !rows[rowIndex])}
          onClick={() => void openOperation(operation)}>{labels[operation]}</Button>,
      )}
      {!!changes.length && <Button type="button" size="xs" disabled={busy || blocked || !!form} onClick={() => void commit()}>
        提交 {changes.length} 项
      </Button>}
      {dirty && <Button type="button" size="xs" variant="ghost" disabled={busy} onClick={() => {
        if (window.confirm("放弃此表全部未提交的行修改？")) reset();
      }}>放弃全部</Button>}
    </div>
    {form && <form onSubmit={stage} className="space-y-2 rounded border p-2">
      <div className="grid grid-cols-[minmax(5rem,1fr)_auto_minmax(5rem,2fr)] items-center gap-2">
        {form.fields.map((field, index) => {
          const column = object.columns[index];
          const type = columnType(column);
          return [
            <label key={`name:${index}`} htmlFor={`${panelId}-field-${index}`} className="break-all">{column.name}</label>,
            <select key={`mode:${index}`} aria-label={`${column.name} 写入模式`} className={controls} value={field.mode}
              onChange={event => changeField(index, { mode: event.target.value as Mode })}>
              <option value="omit">{form.operation === "insert" ? "服务器默认值" : "保留原值"}</option>
              {type && <option value="value">输入值</option>}
              {column.nullable && <option value="null">NULL</option>}
            </select>,
            type === "boolean" ? <select key={`value:${index}`} id={`${panelId}-field-${index}`} className={controls}
              value={field.text === "true" ? "true" : "false"} disabled={field.mode !== "value"}
              onChange={event => changeField(index, { text: event.target.value })}>
              <option value="false">false</option><option value="true">true</option>
            </select> : <input key={`value:${index}`} id={`${panelId}-field-${index}`} className={controls}
              value={field.text} disabled={field.mode !== "value"} placeholder={type === "binary" ? "十六进制" : type}
              maxLength={type === "binary" ? 131072 : 65536} onChange={event => changeField(index, { text: event.target.value })} />,
          ];
        })}
      </div>
      <div className="flex gap-2">
        <Button type="submit" size="xs" disabled={blocked}>暂存{labels[form.operation]}</Button>
        <Button type="button" size="xs" variant="outline" onClick={() => setForm(undefined)}>取消</Button>
      </div>
    </form>}
    {!!changes.length && <ul className="flex flex-wrap gap-2">
      {changes.map((change, index) => <li key={index} className="rounded border px-2">
        <span>{index + 1}. {labels[change.kind]}</span>
        <Button type="button" size="xs" variant="ghost" disabled={busy} onClick={() => setChanges(previous => previous.filter((_, position) => position !== index))}>移除</Button>
      </li>)}
    </ul>}
    {notice && <p role="status">{notice}</p>}
    {error && <p role="alert" className="text-destructive">{error}</p>}
  </section>;
}
