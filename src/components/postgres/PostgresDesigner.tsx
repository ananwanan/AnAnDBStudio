import { useEffect, useState, type FormEvent } from "react";
import type { IDockviewPanelProps } from "dockview-react";
import { registerEditGuard } from "@/lib/edit-lifecycle";
import { Button } from "@/components/ui/button";
import { applyPostgresDdl, previewPostgresDdl } from "@/services/postgres-mutations";
import {
  postgresTypes, type PostgresChange, type PostgresColumn, type PostgresColumnType, type PostgresDdlPlan, type PostgresDdlRequest,
} from "@/services/postgres-mutation-protocol";
import { notifyRemoteSchemaChanged, useRemoteConnections } from "@/stores/remote-workspace";

const options = {
  createSchema: "创建 Schema", dropSchema: "删除空 Schema",
  createTable: "创建表", dropTable: "删除表", renameTable: "重命名表",
  addColumn: "新增字段", renameColumn: "重命名字段", dropColumn: "删除字段",
  alterColumnType: "修改字段类型", setColumnNullability: "修改非空约束",
  addPrimaryKey: "添加主键", addUnique: "添加唯一约束", addForeignKey: "添加外键", dropConstraint: "删除约束",
  createIndex: "创建索引", dropIndex: "删除索引", createView: "创建视图", replaceView: "替换视图", dropView: "删除视图",
  createSequence: "创建序列", dropSequence: "删除序列",
} satisfies Record<PostgresChange["kind"], string>;

type Kind = keyof typeof options;
type Draft = {
  kind: Kind;
  namespace: string;
  table: string;
  name: string;
  column: string;
  columns: PostgresColumn[];
  columnNames: string;
  targetNamespace: string;
  targetTable: string;
  targetColumns: string;
  query: string;
  unique: boolean;
};

const tableKinds = new Set<Kind>([
  "createTable", "dropTable", "renameTable", "addColumn", "renameColumn", "dropColumn",
  "addPrimaryKey", "addUnique", "addForeignKey", "dropConstraint", "createIndex", "alterColumnType", "setColumnNullability",
]);
const names = new Set<Kind>([
  "renameTable", "renameColumn", "addPrimaryKey", "addUnique", "addForeignKey", "dropConstraint",
  "createIndex", "dropIndex", "createView", "replaceView", "dropView", "createSequence", "dropSequence",
]);
const columnLists = new Set<Kind>(["createTable", "addPrimaryKey", "addUnique", "addForeignKey", "createIndex"]);
const control = "w-full rounded border bg-background px-2 py-1";
const defaultColumn: PostgresColumn = { name: "", columnType: "text", notNull: false };

function list(value: string) {
  return value.split(/\r?\n/).filter(name => name !== "");
}

function makeRequest(draft: Draft): PostgresDdlRequest {
  const { kind, namespace, table, name, column, columns, columnNames, targetNamespace, targetTable, targetColumns, query, unique } = draft;
  let change: PostgresChange;
  switch (kind) {
    case "createSchema":
    case "dropSchema": change = { kind }; break;
    case "createTable": change = { kind, table, columns, primaryKey: list(columnNames) }; break;
    case "addColumn": change = { kind, table, column: columns[0] }; break;
    case "renameTable": change = { kind, table, name }; break;
    case "renameColumn": change = { kind, table, column, name }; break;
    case "dropColumn": change = { kind, table, column }; break;
    case "alterColumnType": change = { kind, table, column, columnType: columns[0].columnType }; break;
    case "setColumnNullability": change = { kind, table, column, notNull: columns[0].notNull }; break;
    case "dropTable": change = { kind, table }; break;
    case "createIndex": change = { kind, table, name, columns: list(columnNames), unique }; break;
    case "addPrimaryKey":
    case "addUnique": change = { kind, table, name, columns: list(columnNames) }; break;
    case "addForeignKey": change = { kind, table, name, columns: list(columnNames), targetNamespace, targetTable, targetColumns: list(targetColumns) }; break;
    case "dropConstraint": change = { kind, table, name }; break;
    case "createView":
    case "replaceView": change = { kind, name, query }; break;
    case "dropIndex":
    case "dropView":
    case "createSequence":
    case "dropSequence": change = { kind, name }; break;
  }
  return { namespace, change };
}

export function PostgresDesigner({ api, params }: IDockviewPanelProps<{ connectionId?: string; namespace?: string; table?: string }>) {
  const connectionId = params?.connectionId;
  const connection = useRemoteConnections().find(item => item.id === connectionId);
  const [draft, setDraft] = useState<Draft>(() => ({
    kind: params?.table ? "addColumn" : "createTable", namespace: params?.namespace ?? "public", table: params?.table ?? "",
    name: "", column: "", columns: [defaultColumn], columnNames: "", targetNamespace: "public", targetTable: "", targetColumns: "", query: "", unique: false,
  }));
  const [preview, setPreview] = useState<{ request: PostgresDdlRequest; plan: PostgresDdlPlan }>();
  const [pending, setPending] = useState(false);
  const [message, setMessage] = useState("");
  const [dirty, setDirty] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!connectionId) return;
    return registerEditGuard({
      id: api.id,
      connectionId,
      table: draft.table || "PostgreSQL",
      summary: () => dirty ? "存在未应用的 PostgreSQL 结构草稿" : null,
      saving: () => pending,
      canSave: () => false,
      save: async () => false,
      discard: () => { setDirty(false); setPreview(undefined); },
    });
  }, [api.id, connectionId, dirty, draft.table, pending]);

  function change(update: Partial<Draft>) {
    setDraft(previous => ({ ...previous, ...update }));
    setDirty(true);
    setPreview(undefined);
    setMessage("");
    setError("");
  }

  async function plan(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!connectionId || pending) return;
    setPending(true);
    setMessage("");
    setError("");
    try {
      const request = makeRequest(draft);
      const plan = await previewPostgresDdl(connectionId, request);
      setPreview({ request, plan });
    } catch (failure) {
      setPreview(undefined);
      setError(failure instanceof Error ? failure.message : "无法生成 PostgreSQL 迁移计划。");
    } finally { setPending(false); }
  }

  async function apply() {
    if (!connectionId || !preview || pending) return;
    const confirmation = preview.plan.destructive ? "该迁移可能永久删除数据或结构。确认应用预览中的 SQL？" : "确认应用预览中的 SQL？";
    if (!window.confirm(confirmation)) return;
    setPending(true);
    setError("");
    try {
      await applyPostgresDdl(connectionId, preview.request, preview.plan);
      notifyRemoteSchemaChanged(connectionId);
      setPreview(undefined);
      setMessage("迁移已提交。");
      setDirty(false);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "PostgreSQL 迁移失败。");
    } finally { setPending(false); }
  }

  if (!connection?.connected) return <p className="p-4">连接已关闭。</p>;

  const { kind } = draft;
  const fields = kind === "createTable" ? draft.columns : draft.columns.slice(0, 1);
  return <section className="h-full overflow-auto p-4 text-sm" aria-label="PostgreSQL 结构设计器">
    <form onSubmit={event => void plan(event)}>
      <fieldset disabled={pending} className="grid max-w-4xl grid-cols-2 gap-2">
        <label>操作<select className={control} value={kind} onChange={event => {
          const kind = event.target.value as Kind;
          change({ kind });
        }}>{Object.entries(options).map(([value, title]) => <option value={value} key={value}>{title}</option>)}</select></label>
        <label>Schema<input className={control} required value={draft.namespace} onChange={event => change({ namespace: event.target.value })} /></label>
        {tableKinds.has(kind) && <label>表名<input className={control} required value={draft.table} onChange={event => change({ table: event.target.value })} /></label>}
        {names.has(kind) && <label>{kind === "renameTable" || kind === "renameColumn" ? "新名称" : "对象名称"}
          <input className={control} required value={draft.name} onChange={event => change({ name: event.target.value })} /></label>}
        {(["renameColumn", "dropColumn", "alterColumnType", "setColumnNullability"].includes(kind)) && <label>字段名称
          <input className={control} required value={draft.column} onChange={event => change({ column: event.target.value })} /></label>}
        {kind === "alterColumnType" && <label>目标类型
          <select className={control} value={draft.columns[0].columnType} onChange={event =>
            change({ columns: [{ ...draft.columns[0], columnType: event.target.value as PostgresColumnType }, ...draft.columns.slice(1)] })}>
            {postgresTypes.map(type => <option key={type}>{type}</option>)}
          </select>
        </label>}
        {kind === "setColumnNullability" && <label className="flex items-center gap-1">
          <input type="checkbox" checked={draft.columns[0].notNull} onChange={event =>
            change({ columns: [{ ...draft.columns[0], notNull: event.target.checked }, ...draft.columns.slice(1)] })} />要求非空
        </label>}
        {(kind === "createTable" || kind === "addColumn") && <div className="col-span-2 grid gap-1">
          {fields.map((column, index) => {
            function update(changeColumn: Partial<PostgresColumn>) {
              change({ columns: draft.columns.map((current, position) => position === index ? { ...current, ...changeColumn } : current) });
            }
            return <div key={index} className="flex flex-wrap items-end gap-2 rounded border p-2">
              <label>字段 {index + 1} 名称<input className={control} required value={column.name} onChange={event => update({ name: event.target.value })} /></label>
              <label>类型<select className={control} value={column.columnType} onChange={event => update({ columnType: event.target.value as PostgresColumnType })}>
                {postgresTypes.map(type => <option key={type}>{type}</option>)}
              </select></label>
              <label className="flex items-center gap-1"><input type="checkbox" checked={column.notNull} onChange={event => update({ notNull: event.target.checked })} /> NOT NULL</label>
              {kind === "createTable" && draft.columns.length > 1 && <Button type="button" size="xs" variant="ghost"
                onClick={() => change({ columns: draft.columns.filter((_, position) => position !== index) })}>移除字段</Button>}
            </div>;
          })}
          {kind === "createTable" && <Button type="button" size="sm" variant="outline" disabled={fields.length >= 128}
            onClick={() => change({ columns: [...draft.columns, defaultColumn] })}>新增字段</Button>}
        </div>}
        {columnLists.has(kind) && <label className="col-span-2">{kind === "createTable" ? "主键字段（每行一个，可留空）" : "字段（每行一个）"}
          <textarea className={control} required={kind !== "createTable"} rows={3} value={draft.columnNames} onChange={event => change({ columnNames: event.target.value })} /></label>}
        {kind === "createIndex" && <label className="flex items-center gap-1">
          <input type="checkbox" checked={draft.unique} onChange={event => change({ unique: event.target.checked })} /> 唯一索引</label>}
        {kind === "addForeignKey" && <>
          <label>目标 Schema<input className={control} required value={draft.targetNamespace} onChange={event => change({ targetNamespace: event.target.value })} /></label>
          <label>目标表<input className={control} required value={draft.targetTable} onChange={event => change({ targetTable: event.target.value })} /></label>
          <label className="col-span-2">目标字段（每行一个）
            <textarea className={control} required rows={3} value={draft.targetColumns} onChange={event => change({ targetColumns: event.target.value })} /></label>
        </>}
        {(kind === "createView" || kind === "replaceView") && <label className="col-span-2">视图查询
          <textarea className={`${control} font-mono`} required rows={6} value={draft.query} onChange={event => change({ query: event.target.value })} /></label>}
        <Button size="sm" type="submit">预览 DDL</Button>
      </fieldset>
    </form>
    {error && <p role="alert" className="mt-2 break-words text-destructive">{error}</p>}
    {message && <p role="status" className="mt-2">{message}</p>}
    {preview && <section className="mt-3 max-w-4xl space-y-2">
      <pre className="overflow-auto rounded border bg-muted p-2">{preview.plan.sql}</pre>
      <ul className="list-disc pl-5">{preview.plan.warnings.map(warning => <li key={warning}>{warning}</li>)}</ul>
      <Button size="sm" disabled={pending} variant={preview.plan.destructive ? "destructive" : "default"} onClick={() => void apply()}>应用迁移</Button>
    </section>}
  </section>;
}
