import { useEffect, useState } from "react";
import type { IDockviewPanelProps } from "dockview-react";
import { Button } from "@/components/ui/button";
import type { DockApi } from "@/lib/dock-layout";
import { refreshConnectionTables, registerEditGuard } from "@/lib/edit-lifecycle";
import type {
  SchemaChange, SchemaChangePlan, SchemaMigrationProgress, SqliteColumnDefinition, SqliteColumnType,
  SqliteIndexDraft, SqliteSchemaObject, SqliteSchemaObjectKind,
} from "@/services/ipc-contract";
import { cancelSchemaChange, commitSchemaChange, planSchemaChange } from "@/services/sqlite-schema-change";
import { refreshSqliteSchema, useSqliteWorkspace } from "@/stores/sqlite-workspace";
import { ColumnConstraints } from "./ColumnConstraints";
import { IndexDefinitionFields } from "./IndexDefinitionFields";

type Target = { kind: SqliteSchemaObjectKind; name: string }
  | { kind: Exclude<SqliteSchemaObjectKind, "table">; name?: undefined };
type Params = { connectionId?: string; target?: Target };
type Action = "renameTable" | "renameColumn" | "addColumn" | "replaceTableDefinition" | "reorderColumns" | "changeColumnType" | "dropColumn" | "dropObject" | "defineObject" | "defineIndex";

const inputClass = "min-w-0 rounded border bg-background px-2 py-1";
const objectNames = { table: "表", view: "视图", trigger: "触发器", index: "索引" };
const types = ["integer", "real", "text", "blob", "any", "numeric"] as const;

export function openSqliteSchemaDesigner(api: DockApi, connectionId: string, target: Target) {
  const existing = api.panels.find(panel => {
    if (!panel.id.startsWith("schema-design-")) return false;
    const params = panel.params as Params | undefined;
    return params?.connectionId === connectionId && params.target?.kind === target.kind && params.target.name === target.name;
  });
  if (existing) {
    existing.api.setActive();
    return;
  }
  const reference = api.activePanel ?? api.getPanel("welcome");
  api.addPanel({
    id: `schema-design-${crypto.randomUUID()}`,
    component: "schema-designer",
    tabComponent: "data-tab",
    title: target.name ?? `新建${objectNames[target.kind]}`,
    params: { connectionId, target },
    renderer: "always",
    ...(reference ? { position: { referencePanel: reference.id, direction: reference.id === "explorer" ? "right" : "within" } } : {}),
  });
}

export function SchemaDesignerPanel({ api, params }: IDockviewPanelProps<Params>) {
  const { connectionId, target } = params ?? {};
  const workspace = useSqliteWorkspace();
  const connection = workspace.connections.find(item => item.id === connectionId);
  const schema = connection ? workspace.schemas[connection.id] : undefined;
  if (!connection || !target) return <p className="p-4 text-sm">数据库连接已关闭。</p>;
  return <SchemaDesigner
    id={api.id}
    connectionId={connection.id}
    readOnly={connection.readOnly}
    target={target}
    current={schema?.status === "ready" ? schema.snapshot.objects.find(object => object.kind === target.kind && object.name === target.name) : undefined}
    tables={schema?.status === "ready" ? schema.snapshot.objects.filter(object => object.kind === "table" && object.tableOptions?.tableType === "table" && !object.name.toLowerCase().startsWith("sqlite_")) : []}
    version={schema?.status === "ready" ? schema.snapshot.schemaVersion : undefined}
  />;
}

function SchemaDesigner({ id, connectionId, readOnly, target, current, version, tables }: {
  id: string; connectionId: string; readOnly: boolean; target: Target;
  current?: SqliteSchemaObject; version?: number; tables: readonly SqliteSchemaObject[];
}) {
  const initialAction = target.kind === "table" ? "renameTable"
    : target.kind === "index" && target.name === undefined ? "defineIndex" : "defineObject";
  const [action, setAction] = useState<Action>(initialAction);
  const [name, setName] = useState(target.name ?? "");
  const [selectedColumn, setSelectedColumn] = useState("");
  const [column, setColumn] = useState<SqliteColumnDefinition>({ name: "", columnType: "text", notNull: false, unique: false });
  const [order, setOrder] = useState<string[]>([]);
  const [newType, setNewType] = useState<SqliteColumnType>("text");
  const [progress, setProgress] = useState<SchemaMigrationProgress>();
  const [index, setIndex] = useState<SqliteIndexDraft>({
    table: "", terms: [{ column: "", descending: false }], unique: false,
  });
  const [definition, setDefinition] = useState(current?.ddl ?? "");
  const [baseVersion, setBaseVersion] = useState(version);
  const [dirty, setDirty] = useState(false);
  const [reviewing, setReviewing] = useState(false);
  const [operation, setOperation] = useState<string>();
  const [cancelling, setCancelling] = useState(false);
  const [preview, setPreview] = useState<{ plan: SchemaChangePlan; change: SchemaChange }>();
  const [error, setError] = useState<string>();
  const [completed, setCompleted] = useState(false);
  const busy = !!operation || reviewing;

  function reset() {
    setAction(initialAction);
    setName(target.name ?? "");
    setSelectedColumn("");
    setOrder([]);
    setNewType("text");
    setColumn({ name: "", columnType: "text", notNull: false, unique: false });
    setIndex({ table: "", terms: [{ column: "", descending: false }], unique: false });
    setDefinition(current?.ddl ?? "");
    setBaseVersion(version);
    setDirty(false);
    setPreview(undefined);
    setError(undefined);
  }

  useEffect(() => registerEditGuard({
    id, connectionId, table: target.name ?? objectNames[target.kind],
    summary: () => dirty ? "存在未保存的结构变更" : null,
    saving: () => busy, canSave: () => false, save: async () => false, discard: reset,
  }));

  function update<T>(setter: (next: T) => void, value: T) {
    if (!dirty) setBaseVersion(version);
    setter(value);
    setDirty(true);
    setPreview(undefined);
    setError(undefined);
  }

  function change(): SchemaChange | undefined {
    if (target.kind === "table") {
      switch (action) {
        case "renameTable": return { kind: action, table: target.name, name };
        case "renameColumn": return { kind: action, table: target.name, column: selectedColumn, name };
        case "addColumn": return { kind: action, table: target.name, column };
        case "replaceTableDefinition": return { kind: action, table: target.name, ddl: definition };
        case "reorderColumns": return { kind: action, table: target.name, columns: order };
        case "changeColumnType": return { kind: action, table: target.name, column: selectedColumn, columnType: newType };
        case "dropColumn": return { kind: action, table: target.name, column: selectedColumn };
      }
    } else if (target.kind === "index" && action === "defineIndex") {
      return { ...index, kind: action, name, replace: target.name !== undefined };
    } else if (action === "defineObject") {
      return { kind: action, objectKind: target.kind, name, replace: target.name !== undefined, ddl: definition };
    }
    if (action === "dropObject" && target.name !== undefined) {
      return { kind: action, objectKind: target.kind, name: target.name };
    }
    return undefined;
  }

  async function review() {
    const request = change();
    if (!request || version === undefined) return;
    setReviewing(true);
    setError(undefined);
    setPreview(undefined);
    try {
      const plan = await planSchemaChange(connectionId, request);
      if (plan.schemaVersion !== (dirty ? baseVersion : version)) {
        setError("数据库结构已变更。刷新结构后重置草稿，再重新预览。");
      } else {
        setPreview({ plan, change: request });
      }
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法生成结构变更预览");
    } finally {
      setReviewing(false);
    }
  }

  async function apply() {
    if (!preview || readOnly || preview.plan.schemaVersion !== version) return;
    const token = crypto.randomUUID();
    setOperation(token);
    setProgress(undefined);
    setError(undefined);
    try {
      const result = await commitSchemaChange(connectionId, token, preview.change, preview.plan.schemaVersion, setProgress);
      reset();
      setCompleted(true);
      refreshConnectionTables(connectionId, result.affectedObjects[0] ?? "");
    } catch (failure) {
      setPreview(undefined);
      setError(failure instanceof Error ? failure.message : "未能确认结构变更结果，请刷新核对。");
    } finally {
      await refreshSqliteSchema(connectionId);
      setOperation(undefined);
      setCancelling(false);
    }
  }

  if (completed) return <p className="p-4 text-sm" role="status">结构变更已提交，数据库对象已刷新。</p>;
  const immutable = current?.tableOptions?.tableType && current.tableOptions.tableType !== "table";
  const absent = target.name !== undefined && !current;
  const stale = dirty && version !== undefined && version !== baseVersion;
  return <section className="h-full overflow-auto p-4 text-sm" aria-label="SQLite 结构设计器">
    <header className="mb-3 font-medium">{target.name ?? `新建${objectNames[target.kind]}`}</header>
    {target.kind === "table" && current?.ddl && <details className="mb-3">
      <summary className="cursor-pointer text-muted-foreground">当前表定义</summary>
      <pre className="max-h-48 overflow-auto rounded border bg-muted p-2">{current.ddl}</pre>
    </details>}
    <fieldset disabled={readOnly || busy || Boolean(immutable) || absent} className="space-y-3">
      {(target.name !== undefined || target.kind === "index") && <label className="flex items-center gap-2">操作
        <select className={inputClass} value={action} onChange={event => {
          const next = event.target.value as Action;
          update(setAction, next);
          if (next === "replaceTableDefinition") setDefinition(current?.ddl ?? "");
          if (next === "reorderColumns") setOrder(current?.columns.map(item => item.name) ?? []);
          if (next === "renameTable" || next === "renameColumn") setName("");
          else setName(target.name ?? "");
        }}>
          {target.kind === "table" ? <>
            <option value="renameTable">重命名表</option>
            <option value="renameColumn">重命名字段</option>
            <option value="addColumn">新增字段</option>
            <option value="changeColumnType">修改字段类型</option>
            <option value="reorderColumns">调整字段顺序</option>
            <option value="replaceTableDefinition">编辑约束与完整表定义</option>
            <option value="dropColumn">删除字段</option>
          </> : <>
            {target.kind === "index" && <option value="defineIndex">{target.name ? "重新定义索引" : "可视化索引"}</option>}
            <option value="defineObject">{target.name ? "替换 SQL 定义" : "SQL 定义"}</option>
          </>}
          {target.name !== undefined && <option value="dropObject">删除{objectNames[target.kind]}</option>}
        </select>
      </label>}
      {(action === "dropColumn" || action === "renameColumn" || action === "changeColumnType") && <label className="flex items-center gap-2">字段
        <select className={inputClass} value={selectedColumn} onChange={event => update(setSelectedColumn, event.target.value)}>
          <option value="">选择字段</option>
          {current?.columns.map(item => <option key={item.cid} value={item.name}>{item.name}</option>)}
        </select>
      </label>}
      {(action === "renameColumn" || action === "renameTable" || target.name === undefined) && <label className="flex items-center gap-2">名称
        <input className={inputClass} value={name} maxLength={1024} onChange={event => update(setName, event.target.value)} />
      </label>}
      {action === "changeColumnType" && <label className="flex items-center gap-2">新类型
        <select className={inputClass} value={newType} onChange={event => update(setNewType, event.target.value as SqliteColumnType)}>
          {types.map(type => <option key={type} value={type}>{type.toUpperCase()}</option>)}
        </select>
      </label>}
      {action === "reorderColumns" && <ol className="space-y-1">
        {order.map((field, index) => <li className="flex flex-wrap items-center gap-2 rounded border px-2 py-1" key={field}>
          <span className="min-w-0 flex-1 break-all">{field}</span>
          {([-1, 1] as const).map(direction => {
            const destination = index + direction;
            return <Button key={direction} variant="ghost" size="xs"
              disabled={destination < 0 || destination >= order.length}
              onClick={() => {
                const updated = order.slice();
                [updated[index], updated[destination]] = [updated[destination], updated[index]];
                update(setOrder, updated);
              }}>{direction < 0 ? "上移" : "下移"}</Button>;
          })}
        </li>)}
      </ol>}
      {action === "addColumn" && <div className="flex flex-wrap items-center gap-2">
        <input aria-label="字段名称" className={inputClass} value={column.name}
          maxLength={1024} onChange={event => update(setColumn, { ...column, name: event.target.value })} />
        <select aria-label="字段类型" className={inputClass} value={column.columnType}
          onChange={event => update(setColumn, { ...column, columnType: event.target.value as SqliteColumnType })}>
          {types.map(type => <option key={type} value={type}>{type.toUpperCase()}</option>)}
        </select>
        <label><input type="checkbox" checked={column.notNull}
          onChange={event => update(setColumn, { ...column, notNull: event.target.checked })} /> NOT NULL</label>
        <ColumnConstraints adding column={column} onChange={patch => update(setColumn, { ...column, ...patch })} />
      </div>}
      {action === "defineIndex" && <IndexDefinitionFields draft={index} tables={tables} onChange={value => update(setIndex, value)} />}
      {(action === "defineObject" || action === "replaceTableDefinition") && <label className="block">完整 CREATE 定义
        <textarea className={`${inputClass} mt-1 block w-full font-mono`} rows={10} value={definition}
          maxLength={65536} spellCheck={false} onChange={event => update(setDefinition, event.target.value)} />
      </label>}
      <div className="flex flex-wrap gap-2">
        <Button disabled={version === undefined || stale} onClick={() => void review()}>预览变更</Button>
        <Button variant="outline" onClick={() => void refreshSqliteSchema(connectionId)}>刷新结构</Button>
        <Button variant="ghost" disabled={!dirty} onClick={reset}>重置草稿</Button>
      </div>
    </fieldset>
    {readOnly && <p role="status" className="mt-3">此连接为只读。</p>}
    {immutable && <p role="status" className="mt-3">虚拟表和内部表由 SQLite 模块管理。</p>}
    {absent && <p role="status" className="mt-3">对象未加载或已不存在。请在 Explorer 中刷新确认。</p>}
    {stale && <p role="status" className="mt-3">数据库结构已变更，请重置草稿。</p>}
    {error && <p role="alert" className="mt-3 text-destructive">{error}</p>}
    {preview && <div className="mt-4 space-y-2">
      <p>受影响对象：{preview.plan.affectedObjects.join("、")}</p>
      <ul className="list-inside list-disc">{preview.plan.warnings.map(warning => <li key={warning}>{warning}</li>)}</ul>
      {preview.plan.definitionBefore && preview.plan.definitionAfter && (
        <div className="grid gap-2 lg:grid-cols-2">
          <div className="min-w-0"><h3>变更前</h3><pre className="max-h-48 overflow-auto rounded border bg-muted p-2">{preview.plan.definitionBefore}</pre></div>
          <div className="min-w-0"><h3>变更后</h3><pre className="max-h-48 overflow-auto rounded border bg-muted p-2">{preview.plan.definitionAfter}</pre></div>
        </div>
      )}
      <pre className="max-h-72 overflow-auto rounded border bg-muted p-3">{preview.plan.sql.join("\n")}</pre>
      <Button variant={preview.plan.destructive ? "destructive" : "default"}
        disabled={busy || readOnly || preview.plan.schemaVersion !== version}
        onClick={() => void apply()}>{preview.plan.destructive ? "确认永久删除" : preview.plan.requiresBackup ? "选择备份文件并应用" : "确认应用"}</Button>
    </div>}
    {operation && <div className="mt-3 flex items-center gap-2">
      <span role="status">{cancelling ? "正在取消，等待事务结果…" :
        progress?.stage === "backup" ? `正在备份：${progress.completed} / ${progress.total} 页` :
        progress?.stage === "applying" ? `正在执行第 ${progress.completed + 1} / ${progress.total} 步` :
        progress?.stage === "verifying" ? "正在检查完整性和外键…" : "正在准备结构变更…"}</span>
      <Button size="sm" variant="outline" disabled={cancelling} onClick={() => {
        setCancelling(true);
        void cancelSchemaChange(connectionId, operation).catch(failure => {
          setError(failure instanceof Error ? failure.message : "取消请求失败");
          setCancelling(false);
        });
      }}>取消</Button>
    </div>}
  </section>;
}
