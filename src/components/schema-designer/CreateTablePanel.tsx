import { ColumnConstraints } from "./ColumnConstraints";
import { TableConstraints } from "./TableConstraints";
import { useEffect, useState } from "react";
import type { IDockviewPanelProps } from "dockview-react";
import { Button } from "@/components/ui/button";
import { refreshConnectionTables, registerEditGuard } from "@/lib/edit-lifecycle";
import type { SqliteColumnType, SqliteCreateTablePlan, SqliteTableDraft } from "@/services/ipc-contract";
import { invokeIpc } from "@/services/ipc";
import { refreshSqliteSchema, useSqliteWorkspace } from "@/stores/sqlite-workspace";

const types: readonly SqliteColumnType[] = ["integer", "real", "text", "blob", "any", "numeric"];
const initialDraft: SqliteTableDraft = {
  name: "",
  columns: [{ name: "", columnType: "integer", notNull: false, unique: false }],
  primaryKey: [],
  autoIncrement: false,
  strict: false,
  withoutRowid: false,
};
const inputClass = "min-w-0 rounded border bg-background px-2 py-1";

interface Preview {
  plan: SqliteCreateTablePlan;
  payload: string;
  version: number;
}

export function CreateTablePanel({ api, params }: IDockviewPanelProps<{ connectionId?: string }>) {
  const id = params?.connectionId;
  const workspace = useSqliteWorkspace();
  const connection = workspace.connections.find(item => item.id === id);
  const schema = id ? workspace.schemas[id] : undefined;
  const version = schema?.status === "ready" ? schema.snapshot.schemaVersion : undefined;
  const [draft, setDraft] = useState(initialDraft);
  const [preview, setPreview] = useState<Preview>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [created, setCreated] = useState<string>();

  function reset() {
    setDraft(initialDraft);
    setPreview(undefined);
    setError(undefined);
  }

  useEffect(() => {
    if (!id) return;
    return registerEditGuard({
      id: api.id,
      connectionId: id,
      table: draft.name || "新建表",
      summary: () => draft === initialDraft ? null : "存在未保存的表定义",
      saving: () => busy,
      canSave: () => false,
      save: async () => false,
      discard: reset,
    });
  }, [api.id, busy, draft, id]);

  function update(next: SqliteTableDraft) {
    setDraft(next);
    setPreview(undefined);
    setError(undefined);
    setCreated(undefined);
  }

  function changeColumn(index: number, change: Partial<SqliteTableDraft["columns"][number]>) {
    update({ ...draft, columns: draft.columns.map((column, i) => i === index ? { ...column, ...change } : column) });
  }

  function removeColumn(index: number) {
    update({
      ...draft,
      columns: draft.columns.filter((_, i) => i !== index),
      primaryKey: draft.primaryKey.filter(i => i !== index).map(i => i > index ? i - 1 : i),
      foreignKeys: draft.foreignKeys?.map(key => ({ ...key, columns: key.columns.map(i => i > index ? i - 1 : i) })),
    });
  }

  function moveColumn(index: number, destination: number) {
    const columns = [...draft.columns];
    [columns[index], columns[destination]] = [columns[destination], columns[index]];
    const remap = (i: number) => i === index ? destination : i === destination ? index : i;
    update({ ...draft, columns, primaryKey: draft.primaryKey.map(remap),
      foreignKeys: draft.foreignKeys?.map(key => ({ ...key, columns: key.columns.map(remap) })),
    });
  }

  async function review() {
    if (version === undefined) return;
    setBusy(true);
    setError(undefined);
    try {
      const payload = JSON.stringify(draft);
      const plan = await invokeIpc("plan_sqlite_create_table", { payload });
      setPreview({ plan, payload, version });
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法生成建表预览");
    } finally {
      setBusy(false);
    }
  }

  async function create() {
    if (!id || !preview || preview.version !== version || connection?.readOnly) return;
    setBusy(true);
    setError(undefined);
    try {
      const result = await invokeIpc("create_sqlite_table", {
        id, payload: preview.payload, expectedVersion: preview.version,
      });
      reset();
      setCreated(result.affectedObject);
      refreshConnectionTables(id, result.affectedObject);
    } catch (failure) {
      setPreview(undefined);
      setError(failure instanceof Error ? failure.message : "未能确认建表结果，请核对数据库结构");
    } finally {
      await refreshSqliteSchema(id);
      setBusy(false);
    }
  }

  if (!connection) return <p className="p-4 text-sm">数据库连接已关闭。</p>;

  return (
    <section className="h-full overflow-auto p-4 text-sm" aria-label="SQLite 表设计器">
      <fieldset disabled={busy || connection.readOnly} className="space-y-3">
        <label className="flex items-center gap-2">
          表名
          <input className={inputClass} maxLength={1024} value={draft.name}
            onChange={event => update({ ...draft, name: event.target.value })} />
        </label>
        {draft.columns.map((column, index) => (
          <div key={index} className="flex flex-wrap items-center gap-2 rounded border p-2">
            <input aria-label={`字段 ${index + 1} 名称`} className={inputClass} maxLength={1024}
              value={column.name} onChange={event => changeColumn(index, { name: event.target.value })} />
            <select aria-label={`字段 ${index + 1} 类型`} className={inputClass}
              value={column.columnType} onChange={event => {
                const columnType = types.find(type => type === event.target.value);
                if (columnType) changeColumn(index, { columnType });
              }}>
              {types.map(type => <option key={type} value={type}>{type.toUpperCase()}</option>)}
            </select>
            <label><input type="checkbox" checked={draft.primaryKey.includes(index)} onChange={event => {
              const primaryKey = event.target.checked ? [...draft.primaryKey, index] : draft.primaryKey.filter(i => i !== index);
              update({ ...draft, primaryKey });
            }} /> 主键 {draft.primaryKey.includes(index) ? draft.primaryKey.indexOf(index) + 1 : ""}</label>
            <label><input type="checkbox" checked={column.notNull}
              onChange={event => changeColumn(index, { notNull: event.target.checked })} /> NOT NULL</label>
            <label><input type="checkbox" checked={column.unique}
              onChange={event => changeColumn(index, { unique: event.target.checked })} /> UNIQUE</label>
            <ColumnConstraints column={column} onChange={patch => changeColumn(index, patch)} />
            <Button size="xs" variant="ghost" disabled={index === 0} onClick={() => moveColumn(index, index - 1)}>上移</Button>
            <Button size="xs" variant="ghost" disabled={index === draft.columns.length - 1} onClick={() => moveColumn(index, index + 1)}>下移</Button>
            <Button size="xs" variant="ghost" disabled={draft.columns.length === 1 || draft.foreignKeys?.some(key => key.columns.includes(index))} onClick={() => removeColumn(index)}>移除</Button>
          </div>
        ))}
        <div className="flex flex-wrap items-center gap-3">
          <Button size="xs" variant="outline" disabled={draft.columns.length >= 256}
            onClick={() => update({ ...draft, columns: [...draft.columns, { ...initialDraft.columns[0] }] })}>新增字段</Button>
          <label><input type="checkbox" checked={draft.strict}
            onChange={event => update({ ...draft, strict: event.target.checked })} /> STRICT</label>
          <label><input type="checkbox" checked={draft.withoutRowid}
            onChange={event => update({ ...draft, withoutRowid: event.target.checked })} /> WITHOUT ROWID</label>
          <label><input type="checkbox" checked={draft.autoIncrement}
            onChange={event => update({ ...draft, autoIncrement: event.target.checked })} /> AUTOINCREMENT</label>
        </div>
        <TableConstraints draft={draft} onChange={update} />
        <div className="flex flex-wrap gap-2">
          <Button disabled={version === undefined} onClick={() => void review()}>预览 SQL</Button>
          <Button variant="ghost" disabled={draft === initialDraft} onClick={reset}>重置草稿</Button>
          <Button variant="outline" onClick={() => void refreshSqliteSchema(connection.id)}>刷新结构版本</Button>
        </div>
      </fieldset>
      {connection.readOnly && <p role="status" className="mt-3">此连接为只读。</p>}
      {created && <p role="status" className="mt-3">已创建表 {created}。</p>}
      {error && <p role="alert" className="mt-3 text-destructive">{error}</p>}
      {preview && (
        <div className="mt-3 space-y-2">
          <pre className="overflow-auto rounded border bg-muted p-3">{preview.plan.sql}</pre>
          {preview.version !== version && <p role="status">结构版本已更新，请重新预览。</p>}
          <Button disabled={busy || connection.readOnly || preview.version !== version} onClick={() => void create()}>
            确认创建表
          </Button>
        </div>
      )}
    </section>
  );
}
