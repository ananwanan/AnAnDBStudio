import { useEffect, useState } from "react";
import type { IDockviewPanelProps } from "dockview-react";
import { Button } from "@/components/ui/button";
import { browseRemoteTable, type RemoteBrowseRequest, type RemoteSchemaObject, type RemoteTablePage } from "@/services/remote-database";
import { subscribeRemoteSchemaChanged, useRemoteConnections } from "@/stores/remote-workspace";
import { editPostgresTable } from "@/services/postgres-mutations";
import { postgresWritableType } from "@/services/postgres-mutation-protocol";
import { editMySqlTable } from "@/services/mysql-mutations";
import { RemoteRowEditor, mysqlWritableType } from "./RemoteRowEditor";
import { RemoteImportPanel } from "./RemoteImportPanel";
import { RemoteGrid } from "./RemoteGrid";

export interface RemoteTablePanelParams { connectionId?: string; namespace?: string; table?: string; object?: RemoteSchemaObject }

const PAGE = 50;

export function RemoteTablePanel({ params, api }: IDockviewPanelProps<RemoteTablePanelParams>) {
  const id = params?.connectionId;
  const namespace = params?.namespace;
  const table = params?.table;
  const object = params?.object;
  const connection = useRemoteConnections().find(item => item.id === id);
  const [history, setHistory] = useState([0]);
  const [sort, setSort] = useState("");
  const [descending, setDescending] = useState(false);
  const [filter, setFilter] = useState("");
  const [value, setValue] = useState("");
  const [isNull, setIsNull] = useState(false);
  const [request, setRequest] = useState<Pick<RemoteBrowseRequest, "sort" | "filter">>({ sort: null, filter: null });
  const [revision, setRevision] = useState(0);
  const [schemaChanged, setSchemaChanged] = useState(false);
  const [pending, setPending] = useState(false);
  const [data, setData] = useState<RemoteTablePage>();
  const [error, setError] = useState("");
  const offset = history[history.length - 1] ?? 0;

  useEffect(() => subscribeRemoteSchemaChanged(connectionId => {
    if (id !== connectionId) return;
    setSchemaChanged(true);
    setRevision(previous => previous + 1);
  }), [id]);

  useEffect(() => {
    if (!id || namespace === undefined || table === undefined || !connection?.connected) return;
    let disposed = false;
    setPending(true);
    setError("");
    void browseRemoteTable(id, { namespace, table, offset, limit: PAGE + 1, ...request })
      .then(page => { if (!disposed) setData(page); }, failure => {
        if (!disposed) {
          setData(undefined);
          setError(failure instanceof Error ? failure.message : "无法读取数据页。");
        }
      }).finally(() => { if (!disposed) setPending(false); });
    return () => { disposed = true; };
  }, [id, namespace, table, connection?.connected, request, revision, offset]);

  if (!connection) return <p className="p-4">数据库连接已关闭。</p>;
  const rows = data?.result.rows.slice(0, PAGE) ?? [];
  const postgres = connection.info.dialect === "postgresql";
  const editable = connection.info.capabilities.editableRows &&
    object?.kind === "table" && (postgres || object.attributes?.engine === "InnoDB") &&
    object.columns.some(column => column.primaryKeyPosition !== null);
  const columnsChanged = !!data && !!object && (data.columns.length !== object.columns.length ||
    data.columns.some((column, index) => column.name !== object.columns[index]?.name));
  const editingUnavailable = !connection.connected || schemaChanged || columnsChanged;
  const importable = editable && !editingUnavailable;
  const hasMore = data && (data.result.rows.length > PAGE || data.result.nextOffset !== null);

  return <section className="flex h-full min-h-0 flex-col text-sm" aria-label="远程表数据">
    <form className="flex flex-wrap items-center gap-2 border-b p-2" onSubmit={event => {
      event.preventDefault();
      setHistory([0]);
      setRequest({ sort: sort ? { column: sort, descending } : null, filter: filter ? { column: filter, value: isNull ? null : value } : null });
    }}>
      <label>排序 <select className="rounded border bg-background" value={sort} onChange={event => setSort(event.target.value)}>
        <option value="">默认</option>
        {data?.columns.map(column => <option key={column.name}>{column.name}</option>)}
      </select></label>
      <label><input type="checkbox" checked={descending} onChange={event => setDescending(event.target.checked)} /> 降序</label>
      <label>筛选 <select className="rounded border bg-background" value={filter} onChange={event => setFilter(event.target.value)}>
        <option value="">不限</option>
        {data?.columns.map(column => <option key={column.name}>{column.name}</option>)}
      </select></label>
      <input aria-label="筛选值" className="w-28 rounded border bg-background px-1" disabled={isNull || !filter}
        value={value} onChange={event => setValue(event.target.value)} />
      <label><input type="checkbox" checked={isNull} onChange={event => setIsNull(event.target.checked)} /> NULL</label>
      <Button size="xs" disabled={pending || !connection.connected}>应用</Button>
      <Button type="button" size="xs" variant="outline" disabled={pending} onClick={() => setRevision(previous => previous + 1)}>刷新</Button>
    </form>
    <div className="flex flex-wrap items-center gap-2 p-2">
      <Button variant="outline" size="xs" disabled={pending || history.length < 2} onClick={() => setHistory(previous => previous.slice(0, -1))}>上一页</Button>
      <Button variant="outline" size="xs" disabled={pending || !hasMore || rows.length === 0}
        onClick={() => setHistory(previous => [...previous, offset + rows.length])}>下一页</Button>
      <span>{rows.length === 0 ? "无记录" : `${offset + 1}–${offset + rows.length}`}</span>
      {!connection.connected && <span>连接已断开</span>}
    </div>
    {id && object && editable && <details className="shrink-0 border-y px-2 py-1">
      <summary className="cursor-pointer">编辑数据</summary>
      <RemoteRowEditor panelId={api.id} connection={id} object={object} rows={pending ? [] : rows} offset={offset}
        blocked={editingUnavailable}
        saveChanges={postgres ? editPostgresTable : editMySqlTable}
        columnType={postgres ? postgresWritableType : mysqlWritableType} onCommitted={() => setRevision(previous => previous + 1)} />
    </details>}
    {id && namespace && table && importable && <RemoteImportPanel
      key={JSON.stringify([id, namespace, table])} id={id} panelId={api.id} namespace={namespace} table={table}
      onImported={() => setRevision(previous => previous + 1)} />}
    {pending && <p role="status" className="p-2">读取中…</p>}
    {error && <p role="alert" className="p-2 text-destructive">{error}</p>}
    {data && !pending && <div className="min-h-0 flex-1"><RemoteGrid id={id ?? ""} columns={data.columns} rows={rows} offset={offset} /></div>}
  </section>;
}
