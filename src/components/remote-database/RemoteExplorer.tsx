import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { disconnectRemote, refreshRemoteConnections, useRemoteConnections } from "@/stores/remote-workspace";
import { getRemoteDefinition, getRemoteSchema, type RemoteSchemaObject, type RemoteSchemaSnapshot } from "@/services/remote-database";

const relationKinds = new Set(["table", "view", "materialized_view"]);

interface Props {
  openQuery: (id: string) => void;
  openTable: (id: string, object: RemoteSchemaObject) => void;
}

export function RemoteExplorer({ openQuery, openTable }: Props) {
  const connections = useRemoteConnections();
  const [database, setDatabase] = useState("");
  const [schema, setSchema] = useState<RemoteSchemaSnapshot>();
  const [search, setSearch] = useState("");
  const [ddl, setDdl] = useState<{ name: string; sql: string }>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => { void refreshRemoteConnections().catch(() => {}); }, []);

  async function load(id: string) {
    setBusy(true);
    setDatabase(id);
    setSchema(undefined);
    setDdl(undefined);
    setError("");
    try {
      setSchema(await getRemoteSchema(id));
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法读取远程数据库结构。");
    } finally {
      setBusy(false);
    }
  }

  async function definition(object: RemoteSchemaObject) {
    setBusy(true);
    setError("");
    try {
      const sql = object.definition ?? await getRemoteDefinition(database, object);
      if (sql === null) throw new Error("此对象的定义不可用。");
      setDdl({ name: object.name, sql });
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法读取对象定义。");
    } finally {
      setBusy(false);
    }
  }

  async function close(id: string) {
    if (!window.confirm("关闭此连接会结束正在执行的查询并回滚未提交的事务。继续？")) return;
    setBusy(true);
    try {
      await disconnectRemote(id);
      if (database === id) {
        setDatabase("");
        setSchema(undefined);
        setDdl(undefined);
      }
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "关闭连接失败。");
    } finally {
      setBusy(false);
    }
  }

  if (!connections.length) return null;

  const current = connections.find(connection => connection.id === database);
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
        <Button size="xs" variant="ghost" disabled={busy} onClick={() => void close(connection.id)}>关闭</Button>
      </div>
    </div>)}
    {error && <p role="alert" className="text-destructive">{error}</p>}
    {busy && <p role="status">处理中…</p>}
    {current && schema && <>
      <input className="w-full rounded border bg-background p-1" type="search" aria-label="搜索远程对象"
        placeholder="搜索远程对象" value={search} onChange={event => setSearch(event.target.value)} />
      {schema.namespaces.map(namespace => {
        const objects = schema.objects.filter(object => object.namespace === namespace &&
          (!term || `${object.name} ${object.kind}`.toLocaleLowerCase().includes(term)));
        return <details key={namespace} open={!!term}>
          <summary className="cursor-pointer p-1 font-semibold">{namespace}</summary>
          <ul className="ml-2 border-l pl-2">
            {objects.map(object => <li key={`${object.kind}:${object.parent ?? ""}:${object.name}`} className="mb-1">
              <div className="break-all">{object.name} <span className="text-muted-foreground">{object.kind}</span></div>
              {relationKinds.has(object.kind) && current.info.capabilities.browse &&
                <Button size="xs" variant="ghost" onClick={() => openTable(current.id, object)}>浏览</Button>}
              <Button size="xs" variant="ghost" disabled={busy} onClick={() => void definition(object)}>定义</Button>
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
