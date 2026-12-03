import { lazy, Suspense, useEffect, useRef, useState } from "react";
import type { IDockviewPanelProps } from "dockview-react";
import { SqlTools } from "@/components/sql-tools/SqlTools";
import { useSqlExecution, recordQueryHistory } from "@/stores/sql-execution";
import { Button } from "@/components/ui/button";
import { cancelRemoteQuery, getRemoteResultPage, getRemoteSchema, pollRemoteQuery, startRemoteQuery } from "@/services/remote-database";
import type { RemoteJobStatus, RemoteResultPage } from "@/services/remote-protocol";
import { refreshRemoteConnections, useRemoteConnections } from "@/stores/remote-workspace";
import { RemoteExportControl } from "./RemoteExportControl";
import { RemoteGrid } from "./RemoteGrid";

const Editor = lazy(() => import("@/components/workbench/MonacoSqlEditor").then(module => ({ default: module.MonacoSqlEditor })));
const PAGE = 50;

function explainError(failure: unknown) {
  return failure instanceof Error ? failure.message : "远程查询失败。";
}

export function RemoteQueryPanel({ api, params }: IDockviewPanelProps<{ connectionId?: string }>) {
  const id = params?.connectionId;
  const connection = useRemoteConnections().find(item => item.id === id);
  const [sql, setSql] = useState("");
  const [script, setScript] = useState(false);
  const [timeout, setTimeoutSeconds] = useState(30);
  const [pending, setPending] = useState(false);
  const [job, setJob] = useState<string>();
  const [status, setStatus] = useState<RemoteJobStatus>();
  const [error, setError] = useState("");
  const [marker, setMarker] = useState<{ offset: number; message: string }>();
  const { history: recent } = useSqlExecution();
  const history = recent.filter(item => item.connectionId === id && item.sql);
  const [selection, setSelection] = useState({ sql: "", offset: 0 });
  const [completionItems, setCompletionItems] = useState<readonly string[]>();
  const [catalogPending, setCatalogPending] = useState(false);
  const [statement, setStatement] = useState(0);
  const [offsets, setOffsets] = useState([0]);
  const [page, setPage] = useState<RemoteResultPage>();
  const executed = useRef({ text: "", offset: 0 });
  const activeJob = useRef<string | undefined>(undefined);
  const mounted = useRef(false);
  const offset = offsets[offsets.length - 1] ?? 0;
  const result = status?.results[statement];
  const waiting = pending || Boolean(job && (!status || status.running));

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (id && activeJob.current) void cancelRemoteQuery(id, activeJob.current).catch(() => {});
    };
  }, [id]);

  useEffect(() => {
    if (!id || !job) return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    async function poll() {
      if (!id || !job) return;
      try {
        const next = await pollRemoteQuery(id, job);
        if (disposed) return;
        setStatus(next);
        if (next.running) {
          timer = setTimeout(() => void poll(), 180);
          return;
        }
        activeJob.current = undefined;
        recordQueryHistory({
          sql: executed.current.text, connectionId: id, time: new Date().toISOString(),
          elapsedMs: next.elapsedMs, statementCount: next.results.length,
          status: next.error ? next.error.kind === "cancelled" ? "cancelled" : next.error.kind === "timed_out" ? "timedOut" : "failed" : "completed",
        });
        if (next.error) {
          setError(next.error.sqlState ? `[${next.error.sqlState}] ${next.error.message}` : next.error.message);
          if (next.error.position && executed.current.text) {
            const before = Array.from(executed.current.text).slice(0, next.error.position - 1).join("");
            setMarker({ offset: executed.current.offset + before.length, message: next.error.message });
          }
        }
        void refreshRemoteConnections().catch(() => {});
      } catch (failure) {
        if (disposed) return;
        activeJob.current = undefined;
        setJob(undefined);
        setError(explainError(failure));
      }
    }

    void poll();
    return () => {
      disposed = true;
      clearTimeout(timer);
    };
  }, [id, job]);

  useEffect(() => {
    if (!id || !job || !status || status.running || !result?.columns.length) return;
    let disposed = false;
    setPage(undefined);
    void getRemoteResultPage(id, job, statement, offset, PAGE).then(value => {
      if (!disposed) setPage(value);
    }, failure => {
      if (!disposed) setError(explainError(failure));
    });
    return () => { disposed = true; };
  }, [id, job, status, result, statement, offset]);

  async function run(text: string, start: number) {
    if (!id || !connection?.connected || waiting || !text.trim()) return;
    if (!window.confirm("SQL 可能写入或删除数据，EXPLAIN ANALYZE 会执行语句。已提交的修改不会因取消而撤销。继续？")) return;
    setPending(true);
    setError("");
    setMarker(undefined);
    setStatus(undefined);
    setPage(undefined);
    setStatement(0);
    setOffsets([0]);
    setJob(undefined);
    executed.current = { text, offset: start };
    try {
      const next = await startRemoteQuery(id, { sql: text, script, timeoutMs: timeout * 1000 });
      if (!mounted.current) {
        await cancelRemoteQuery(id, next);
        return;
      }
      activeJob.current = next;
      setJob(next);
    } catch (failure) {
      setError(explainError(failure));
    } finally {
      setPending(false);
    }
  }

  async function cancel() {
    if (!id || !job) return;
    try { await cancelRemoteQuery(id, job); }
    catch (failure) { setError(explainError(failure)); }
  }

  if (!connection) return <p className="p-4">连接已关闭。</p>;

  return <section className="flex h-full min-h-0 flex-col text-sm" aria-label="远程数据库 SQL 编辑器">
    <div className="flex flex-wrap items-center gap-2 border-b p-2">
      <Button size="sm" disabled={waiting || !connection.connected} onClick={() => {
        void run(selection.sql || sql, selection.sql ? selection.offset : 0);
      }}>执行</Button>
      <Button size="sm" variant="outline" disabled={!job || !waiting} onClick={() => void cancel()}>取消</Button>
      <label className="flex items-center gap-1"><input type="checkbox" checked={script} disabled={waiting}
        onChange={event => setScript(event.target.checked)} />脚本模式</label>
      <label>超时（秒） <input type="number" min="1" max="300" className="w-16 rounded border bg-background"
        value={timeout} onChange={event => {
          const value = event.target.valueAsNumber;
          if (Number.isInteger(value) && value >= 1 && value <= 300) setTimeoutSeconds(value);
        }} /></label>
      <select disabled={waiting || history.length === 0} aria-label="会话查询历史" className="max-w-48 rounded border bg-background" value=""
        onChange={event => { const item = history[Number(event.target.value)]; if (item) setSql(item.sql); }}>
        <option value="">会话查询历史</option>
        {history.map((item, index) => <option key={index} value={index}>{item.sql.slice(0, 96)}</option>)}
      </select>
      <Button size="sm" variant="outline" disabled={waiting || catalogPending || !connection.connected} onClick={() => {
        if (!id) return;
        setCatalogPending(true);
        void getRemoteSchema(id).then(schema => {
          if (!mounted.current) return;
          setCompletionItems(schema.objects.filter(object => object.kind === "table" || object.kind === "view")
            .flatMap(object => [object.namespace, object.name, ...object.columns.map(column => column.name)]));
        }, failure => {
          if (mounted.current) setError(explainError(failure));
        }).finally(() => { if (mounted.current) setCatalogPending(false); });
      }}>{catalogPending ? "读取结构…" : "加载结构补全"}</Button>
      {!connection.connected && <span>连接已断开</span>}
    </div>
    <SqlTools value={sql} selection={selection} replaceValue={setSql} running={waiting} dialect={connection.info.dialect} />
    <div className="h-1/3 min-h-32 border-b">
      <Suspense fallback={<p>编辑器载入中…</p>}>
        <Editor id={api.id} language={connection.info.dialect === "postgresql" ? "pgsql" : "mysql"}
          value={sql} onChange={value => { setSql(value); setMarker(undefined); }}
          onSelection={(text, offset) => setSelection({ sql: text, offset })}
          completionItems={completionItems}
          onRun={(text, start) => void run(text, start)} error={marker} />
      </Suspense>
    </div>
    {error && <p role="alert" className="break-words p-2 text-destructive">{error}</p>}
    {waiting && <p role="status" className="p-2">执行中…</p>}
    {status && !status.running && <div className="flex flex-wrap items-center gap-2 p-2">
      <span>耗时 {status.elapsedMs} ms</span>
      {status.results.length > 0 && <select aria-label="语句结果" className="rounded border bg-background" value={statement}
        onChange={event => { setStatement(Number(event.target.value)); setOffsets([0]); }}>
        {status.results.map((entry, index) => <option key={index} value={index}>语句 {index + 1} · {entry.totalRows} 行</option>)}
      </select>}
      {result?.affectedRows !== null && result?.affectedRows !== undefined && <span>影响行数 {result.affectedRows}</span>}
      {result && !result.complete && <span>部分结果</span>}
      {id && job && result?.complete && result.columns.length > 0 &&
        <RemoteExportControl key={`${id}:${job}:${statement}`} id={id} job={job} statement={statement} />}
      <Button variant="outline" size="xs" disabled={offsets.length < 2} onClick={() => setOffsets(previous => previous.slice(0, -1))}>上一页</Button>
      <Button variant="outline" size="xs" disabled={page?.nextOffset == null} onClick={() => {
        const next = page?.nextOffset;
        if (next != null) setOffsets(previous => [...previous, next]);
      }}>下一页</Button>
    </div>}
    {job && result && page && <div className="min-h-0 flex-1">
      <RemoteGrid id={`${id}:${job}:${statement}`} columns={result.columns} rows={page.rows} offset={offset} />
    </div>}
  </section>;
}
