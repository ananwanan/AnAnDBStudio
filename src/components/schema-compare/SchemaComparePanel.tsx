import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { previewRemoteSchemaSync, type RemoteSchemaSyncPreview } from "@/services/remote-database";
import type { RemoteSchemaSource } from "@/services/schema-sources";
import { previewSqliteSchemaSync, type SchemaSyncPreview } from "@/services/schema-sync";
import { getSqliteSchema } from "@/services/sqlite-schema";
import { saveWorkbenchFile } from "@/services/workbench-files";
import { useSqliteWorkspace } from "@/stores/sqlite-workspace";
import { compareSchemas, sqliteComparison, type CompareObject, type ObjectDifference, type CompareSnapshot } from "./compare";

const fieldClass = "max-w-52 rounded border border-input bg-background px-2 py-1 text-xs";

function Definition({ title, object }: { title: string; object: CompareObject | null }) {
  return <section className="min-w-0 space-y-2">
    <h3 className="text-xs font-semibold">{title}</h3>
    {object ? <>
      <div className="max-h-40 overflow-auto rounded border">
        {object.columns.length ? <table className="w-full border-collapse text-left text-xs">
          <thead className="sticky top-0 bg-muted"><tr>
            <th className="px-2 py-1">列</th><th className="px-2 py-1">类型</th><th className="px-2 py-1">约束和默认值</th>
          </tr></thead>
          <tbody>{object.columns.map(column => <tr key={column.name} className="border-t">
            <td className="px-2 py-1">{column.name}</td><td className="px-2 py-1">{column.typeName || "—"}</td>
            <td className="whitespace-pre-wrap break-all px-2 py-1">
              {[column.primaryKeyPosition && `PK ${column.primaryKeyPosition}`, !column.nullable && "NOT NULL", column.defaultSql].filter(Boolean).join(" · ") || "—"}
            </td>
          </tr>)}</tbody>
        </table> : <p className="p-2 text-xs text-muted-foreground">无列定义。</p>}
      </div>
      <pre className="max-h-56 overflow-auto whitespace-pre-wrap break-words rounded border bg-muted/40 p-2 text-xs">
        {object.definition ?? "此对象未提供原始 DDL。"}
      </pre>
    </> : <p className="text-xs text-muted-foreground">无此对象。</p>}
  </section>;
}

function DifferenceItem({ difference }: { difference: ObjectDifference }) {
  const [expanded, setExpanded] = useState(false);
  const object = difference.left ?? difference.right;
  if (!object) return null;
  const label = !difference.right ? "仅源库" : !difference.left ? "仅目标库" : "已变化";
  const changed = [...difference.aspects, ...(difference.columns.length ? [`列：${difference.columns.join("、")}`] : [])];
  return <details className="group p-2" onToggle={event => setExpanded(event.currentTarget.open)}>
    <summary className="cursor-pointer text-sm">
      <span className="mr-2 rounded bg-muted px-1.5 py-0.5 text-xs">{label}</span>
      <span className="break-all font-medium">{object.namespace}.{object.name}</span>
      <span className="ml-2 text-xs text-muted-foreground">{object.kind}</span>
    </summary>
    {expanded && <div className="space-y-2 px-2 py-2">
      {changed.length > 0 && <p className="break-words text-xs text-muted-foreground">{changed.join(" · ")}</p>}
      <div className="grid gap-3 md:grid-cols-2">
        <Definition title="源库" object={difference.left} />
        <Definition title="目标库" object={difference.right} />
      </div>
    </div>}
  </details>;
}

export function SchemaDiffList({ differences }: { differences: readonly ObjectDifference[] }) {
  if (!differences.length) return <p className="p-3 text-sm text-muted-foreground">结构快照没有差异。</p>;
  return <div className="divide-y rounded border">
    {differences.map(difference => <DifferenceItem difference={difference} key={difference.id} />)}
  </div>;
}

interface Catalog {
  snapshot: CompareSnapshot;
  namespaces: readonly string[];
  version?: number;
}
interface Compared {
  source: Catalog;
  target: Catalog;
}

const EMPTY_REMOTE: readonly RemoteSchemaSource[] = [];

export function SchemaComparePanel({ remoteSources = EMPTY_REMOTE }: { remoteSources?: readonly RemoteSchemaSource[] }) {
  const { connections, selectedId } = useSqliteWorkspace();
  const [sourceId, setSourceId] = useState(selectedId ?? "");
  const [targetId, setTargetId] = useState("");
  const [sourceNamespace, setSourceNamespace] = useState("");
  const [targetNamespace, setTargetNamespace] = useState("");
  const [includeIndexRemovals, setIncludeIndexRemovals] = useState(false);
  const [compared, setCompared] = useState<Compared | null>(null);
  const [preview, setPreview] = useState<SchemaSyncPreview | null>(null);
  const [remotePreview, setRemotePreview] = useState<RemoteSchemaSyncPreview | null>(null);
  const [previewObject, setPreviewObject] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const sourceRemote = remoteSources.find(item => item.id === sourceId);
  const targetRemote = remoteSources.find(item => item.id === targetId);
  const sourceLocal = connections.find(item => item.id === sourceId);
  const targetLocal = connections.find(item => item.id === targetId);
  const isLocal = Boolean(sourceLocal && targetLocal);
  const sameRemote = Boolean(sourceRemote && targetRemote && sourceRemote.dialect === targetRemote.dialect);
  const comparingOneRemote = sameRemote && sourceId === targetId;
  const valid = (isLocal && sourceId !== targetId) || sameRemote;
  const differences = useMemo(() => {
    if (!compared || Boolean(sourceNamespace) !== Boolean(targetNamespace) ||
      (comparingOneRemote && (!sourceNamespace || sourceNamespace === targetNamespace))) return null;
    return compareSchemas(compared.source.snapshot, compared.target.snapshot, {
      leftNamespace: sourceNamespace || undefined,
      rightNamespace: targetNamespace || undefined,
      sqliteNames: isLocal,
    });
  }, [compared, isLocal, comparingOneRemote, sourceNamespace, targetNamespace]);
  const filtered = differences?.filter(difference => {
    const object = difference.left ?? difference.right;
    return object && `${object.namespace}.${object.name} ${object.kind}`.toLowerCase().includes(filter.trim().toLowerCase());
  });

  const expectedKind = sourceRemote?.dialect === "postgresql" ? "view" : "table";
  const remoteCandidates = differences?.flatMap(difference =>
    difference.left && !difference.right && difference.left.kind === expectedKind ? [difference.left] : []) ?? [];
  const previewNamespaceSupported = Boolean(sourceNamespace && targetNamespace) &&
    (sourceRemote?.dialect !== "postgresql" || sourceNamespace === targetNamespace);

  function reset() {
    setSourceNamespace("");
    setTargetNamespace("");
    setCompared(null);
    setPreview(null);
    setRemotePreview(null);
    setPreviewObject("");
    setError(null);
    setStatus(null);
    setIncludeIndexRemovals(false);
  }

  async function run(operation: () => Promise<void>) {
    setPending(true);
    setError(null);
    setStatus(null);
    try {
      await operation();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法读取结构。");
    } finally {
      setPending(false);
    }
  }

  const options = [
    ...connections.map(connection => <option key={connection.id} value={connection.id} title={connection.path}>
      {connection.path.split(/[/\\]/).pop() || connection.path} · SQLite
    </option>),
    ...remoteSources.map(connection => <option key={connection.id} value={connection.id}>{connection.label}</option>),
  ];
  return <section className="flex h-full min-h-0 flex-col bg-background" aria-label="结构比较">
    <div className="shrink-0 space-y-2 border-b bg-card px-3 py-2">
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-1 text-xs">源库
          <select value={sourceId} disabled={pending} className={fieldClass} onChange={event => {
            setSourceId(event.target.value);
            reset();
          }}><option value="">选择连接</option>{options}</select>
        </label>
        <Button size="sm" variant="ghost" disabled={pending || !valid} onClick={() => {
          setSourceId(targetId);
          setTargetId(sourceId);
          reset();
        }}>交换方向</Button>
        <label className="flex items-center gap-1 text-xs">目标库
          <select value={targetId} disabled={pending} className={fieldClass} onChange={event => {
            setTargetId(event.target.value);
            reset();
          }}><option value="">选择连接</option>{options}</select>
        </label>
        <Button size="sm" variant="outline" disabled={pending || !valid} onClick={() => void run(async () => {
          setCompared(null);
          setPreview(null);
          setRemotePreview(null);
          setPreviewObject("");
          if (sourceRemote && targetRemote) {
            const sourcePromise = sourceRemote.load();
            const [source, target] = await Promise.all([
              sourcePromise, sourceId === targetId ? sourcePromise : targetRemote.load(),
            ]);
            if (sourceId !== targetId && source.namespaces.length === 1 && target.namespaces.length === 1) {
              setSourceNamespace(source.namespaces[0]);
              setTargetNamespace(target.namespaces[0]);
            }
            setCompared({
              source: { snapshot: source, namespaces: source.namespaces },
              target: { snapshot: target, namespaces: target.namespaces },
            });
          } else {
            const [source, target] = await Promise.all([getSqliteSchema(sourceId), getSqliteSchema(targetId)]);
            setCompared({
              source: { snapshot: sqliteComparison(source), namespaces: [source.schema], version: source.schemaVersion },
              target: { snapshot: sqliteComparison(target), namespaces: [target.schema], version: target.schemaVersion },
            });
          }
        })}>比较</Button>
        {differences && <input className={fieldClass} value={filter} type="search" aria-label="筛选差异"
          placeholder="筛选对象差异" onChange={event => setFilter(event.target.value)} />}
      </div>
      {compared && sameRemote && <div className="flex flex-wrap gap-2">
        <label className="flex items-center gap-1 text-xs">源 Schema
          <select className={fieldClass} value={sourceNamespace} disabled={pending} onChange={event => {
            setSourceNamespace(event.target.value);
            setPreviewObject("");
            setRemotePreview(null);
          }}>
            <option value="">{comparingOneRemote ? "请选择" : "全部"}</option>
            {compared.source.namespaces.map(namespace => <option key={namespace}>{namespace}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-1 text-xs">目标 Schema
          <select className={fieldClass} value={targetNamespace} disabled={pending} onChange={event => {
            setTargetNamespace(event.target.value);
            setPreviewObject("");
            setRemotePreview(null);
          }}>
            <option value="">{comparingOneRemote ? "请选择" : "全部"}</option>
            {compared.target.namespaces.map(namespace => <option key={namespace}>{namespace}</option>)}
          </select>
        </label>
      </div>}
      {compared && sameRemote && previewNamespaceSupported && <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-1 text-xs">
          {expectedKind === "view" ? "预览缺失视图" : "预览缺失表"}
          <select className={fieldClass} value={previewObject} disabled={pending} onChange={event => {
            setPreviewObject(event.target.value);
            setRemotePreview(null);
          }}>
            <option value="">选择对象</option>
            {remoteCandidates.map(object => <option key={object.name}>{object.name}</option>)}
          </select>
        </label>
        <Button size="sm" variant="outline" disabled={pending || !previewObject} onClick={() => void run(async () => {
          setRemotePreview(null);
          setRemotePreview(await previewRemoteSchemaSync({ sourceId, targetId, sourceNamespace, targetNamespace, objectName: previewObject }));
        })}>生成 SQL 预览</Button>
      </div>}
      {compared && valid && isLocal && <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-1 text-xs">
          <input type="checkbox" checked={includeIndexRemovals} disabled={pending} onChange={event => {
            setIncludeIndexRemovals(event.target.checked);
            setPreview(null);
          }} />预览移除目标库独有的索引
        </label>
        <Button size="sm" variant="outline" disabled={pending} onClick={() => {
          if (includeIndexRemovals && !window.confirm("计划可能删除目标库的索引，改变唯一性约束或查询性能。生成这类语句供审阅？")) return;
          void run(async () => {
            setPreview(null);
            const plan = await previewSqliteSchemaSync(sourceId, targetId, includeIndexRemovals);
            if (plan.sourceVersion !== compared.source.version || plan.targetVersion !== compared.target.version) {
              throw new Error("数据库结构已变更，请重新比较。");
            }
            setPreview(plan);
          });
        }}>生成 SQL 预览</Button>
      </div>}
      {pending && <p role="status" className="text-xs text-muted-foreground">正在处理…</p>}
      {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
      {status && <p role="status" className="text-xs text-muted-foreground">{status}</p>}
    </div>
    <div className="min-h-0 flex-1 space-y-3 overflow-auto p-3">
      {!compared && !pending && <p className="text-sm text-muted-foreground">选择两个同类型的连接，或比较同一个远程连接的两个 Schema。</p>}
      {remotePreview && <section aria-label="远程同步 SQL 预览" className="space-y-2 rounded border p-3">
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="text-sm font-medium">同步 SQL 预览</h3>
          <span className={`text-xs ${remotePreview.transactional ? "text-muted-foreground" : "text-destructive"}`}>
            {remotePreview.transactional ? "事务化 DDL" : "DDL 隐式提交"}
          </span>
          <Button size="sm" variant="outline" disabled={pending} onClick={() => void run(async () => {
            if (await saveWorkbenchFile("sql", remotePreview.sql)) setStatus("已保存 SQL。");
          })}>保存 SQL</Button>
        </div>
        <ul className="list-disc pl-4 text-xs text-muted-foreground">
          {remotePreview.warnings.map(warning => <li key={warning}>{warning}</li>)}
        </ul>
        <pre className="max-h-52 overflow-auto whitespace-pre-wrap break-words rounded bg-muted/40 p-2 text-xs">{remotePreview.sql}</pre>
      </section>}
      {preview && <section aria-label="同步 SQL 预览" className="space-y-2 rounded border p-3">
        <div className="flex items-center gap-2">
          <h3 className="text-sm font-medium">同步 SQL 预览</h3>
          {preview.destructive && <span className="text-xs text-destructive">包含删除索引语句</span>}
          <Button size="sm" variant="outline" disabled={pending || !preview.sql} onClick={() => {
            if (preview.destructive && !window.confirm("导出的 SQL 包含删除索引语句。确认保存供审阅？")) return;
            void run(async () => {
              if (await saveWorkbenchFile("sql", preview.sql)) setStatus("已保存 SQL。");
            });
          }}>保存 SQL</Button>
        </div>
        <pre className="max-h-52 overflow-auto whitespace-pre-wrap break-words rounded bg-muted/40 p-2 text-xs">
          {preview.sql || "没有可自动生成的语句。"}
        </pre>
        {preview.needsReview.length > 0 && <details>
          <summary className="cursor-pointer text-xs">需要人工审阅（{preview.needsReview.length}）</summary>
          <ul className="max-h-40 list-disc overflow-auto pl-4 text-xs text-muted-foreground">
            {preview.needsReview.map((item, index) => <li key={index} className="break-words">{item}</li>)}
          </ul>
        </details>}
      </section>}
      {compared && sameRemote && !filtered &&
        <p className="text-sm text-muted-foreground">
          {comparingOneRemote ? "请选择两个不同的 Schema。" : "请选择两侧的 Schema，或同时比较全部 Schema。"}
        </p>}
      {filtered && <SchemaDiffList differences={filtered} />}
    </div>
  </section>;
}
