import { useEffect, useState } from "react";
import { protectEdits } from "@/lib/edit-lifecycle";
import { MySqlDesigner, type DesignerTarget } from "@/components/mysql/MySqlDesigner";
import { Button } from "@/components/ui/button";
import { disconnectRemote, refreshRemoteConnections, subscribeRemoteSchemaChanged, useRemoteConnections } from "@/stores/remote-workspace";
import { getRemoteDefinition, getRemoteSchema, type RemoteSchemaObject, type RemoteSchemaSnapshot } from "@/services/remote-database";

const relationKinds = new Set(["table", "view", "materialized_view"]);

interface Props {
  openQuery: (id: string) => void;
  openTable: (id: string, object: RemoteSchemaObject) => void;
  openPostgresDesigner?: (id: string, namespace?: string, table?: string) => void;
}

export function RemoteExplorer({ openQuery, openTable, openPostgresDesigner }: Props) {
  const connections = useRemoteConnections();
  const [database, setDatabase] = useState("");
  const [schema, setSchema] = useState<RemoteSchemaSnapshot>();
  const [search, setSearch] = useState("");
  const [ddl, setDdl] = useState<{ name: string; sql: string }>();
  const [designer, setDesigner] = useState<DesignerTarget>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => { void refreshRemoteConnections().catch(() => {}); }, []);

  async function load(id: string) {
    setBusy(true);
    setDatabase(id);
    setSchema(undefined);
    setDdl(undefined);
    setDesigner(undefined);
    setError("");
    try {
      setSchema(await getRemoteSchema(id));
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法读取远程数据库结构。");
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => subscribeRemoteSchemaChanged(id => {
    if (id === database && !busy) void load(id);
  }), [database, busy]);

  async function definition(object: RemoteSchemaObject) {
    setBusy(true);
    setError("");
    try {
      const sql = mysql ? (await getRemoteDefinition(database, object)) ?? object.definition :
        object.definition ?? await getRemoteDefinition(database, object);
      if (sql === null) throw new Error("此对象的定义不可用。");
      setDdl({ name: object.name, sql });
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法读取对象定义。");
    } finally {
      setBusy(false);
    }
  }

  async function close(id: string) {
    if (!(await protectEdits("关闭远程连接", guard => guard.connectionId === id))) return;
    if (!window.confirm("关闭此连接会结束正在执行的查询并回滚未提交的事务。继续？")) return;
    if (!await protectEdits("关闭远程连接前处理草稿", guard => guard.connectionId === id)) return;
    setBusy(true);
    try {
      await disconnectRemote(id);
      if (database === id) {
        setDatabase("");
        setSchema(undefined);
        setDdl(undefined);
        setDesigner(undefined);
      }
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "关闭连接失败。");
    } finally {
      setBusy(false);
    }
  }

  if (!connections.length) return null;

  const current = connections.find(connection => connection.id === database);
  const mysql = current?.info.dialect === "mysql" || current?.info.dialect === "mariadb";
  const canDesign = mysql && current?.info.capabilities.schemaDesigner;
  const term = search.trim().toLocaleLowerCase();
  return <section aria-label="远程数据库" className="space-y-2 border-t pt-3 text-xs">
    {connections.map(connection => <div key={connection.id} className="rounded border p-2">
      <button className="block max-w-full truncate text-left font-medium" type="button"
        disabled={busy || !connection.connected} title={connection.info.version} onClick={() => void load(connection.id)}>
        {connection.config.database} · {connection.config.host} · {connection.info.dialect}
      </button>
      <div className="mt-1 flex flex-wrap items-center gap-1">
        {!connection.connected && <span>已断开</span>}
        {connection.info.capabilities.query && <Button size="xs" variant="ghost"
          disabled={!connection.connected} onClick={() => openQuery(connection.id)}>SQL</Button>}
        {connection.info.dialect === "postgresql" && connection.info.capabilities.schemaDesigner && openPostgresDesigner &&
          <Button size="xs" variant="ghost" disabled={!connection.connected} onClick={() => openPostgresDesigner(connection.id)}>结构设计</Button>}
        <Button size="xs" variant="ghost" disabled={busy} onClick={() => void close(connection.id)}>关闭</Button>
      </div>
    </div>)}
    {error && <p role="alert" className="text-destructive">{error}</p>}
    {busy && <p role="status">处理中…</p>}
    {current && schema && <>
      {canDesign && <Button size="xs" variant="outline" disabled={busy}
        onClick={() => setDesigner({ kind: "createDatabase", namespace: current.config.database })}>创建数据库</Button>}
      {designer && <MySqlDesigner key={designer.kind === "object" ? `${designer.namespace}:${designer.object.name}:${designer.object.kind}` : `${designer.kind}:${designer.namespace}`}
        connection={current.id} target={designer} onClose={() => setDesigner(undefined)} onApplied={() => void load(current.id)} />}
      <input className="w-full rounded border bg-background p-1" type="search" aria-label="搜索远程对象"
        placeholder="搜索远程对象" value={search} onChange={event => setSearch(event.target.value)} />
      {schema.namespaces.map(namespace => {
        const objects = schema.objects.filter(object => object.namespace === namespace &&
          (!term || `${object.name} ${object.kind}`.toLocaleLowerCase().includes(term)));
        return <details key={namespace} open={!!term}>
          <summary className="cursor-pointer p-1 font-semibold">{namespace}</summary>
          {canDesign && <div>
            <Button size="xs" variant="ghost" disabled={busy} onClick={() => setDesigner({ kind: "createTable", namespace })}>建表</Button>
            <Button size="xs" variant="ghost" disabled={busy} onClick={() => setDesigner({ kind: "createView", namespace })}>创建视图</Button>
          </div>}
          <ul className="ml-2 border-l pl-2">
            {objects.map(object => <li key={`${object.kind}:${object.parent ?? ""}:${object.name}`} className="mb-1">
              <div className="break-all">{object.name} <span className="text-muted-foreground">{object.kind}</span></div>
              {relationKinds.has(object.kind) && current.info.capabilities.browse &&
                <Button size="xs" variant="ghost" onClick={() => openTable(current.id, object)}>浏览</Button>}
              {object.kind === "table" && current.info.dialect === "postgresql" && current.info.capabilities.schemaDesigner && openPostgresDesigner &&
                <Button size="xs" variant="ghost" onClick={() => openPostgresDesigner(current.id, namespace, object.name)}>结构设计</Button>}
              <Button size="xs" variant="ghost" disabled={busy} onClick={() => void definition(object)}>定义</Button>
              {canDesign && ["table", "view", "trigger"].includes(object.kind) && <Button size="xs" variant="ghost" disabled={busy}
                onClick={() => setDesigner({ kind: "object", namespace: object.namespace, object })}>结构操作</Button>}
            </li>)}
          </ul>
        </details>;
      })}
    </>}
    {ddl && <section className="rounded border p-2">
      <Button size="xs" variant="ghost" onClick={() => setDdl(undefined)}>关闭定义</Button>
      <pre aria-label={ddl.name} className="max-h-52 overflow-auto whitespace-pre-wrap break-all">{ddl.sql}</pre>
    </section>}
  </section>;
}
