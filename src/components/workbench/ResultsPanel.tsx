import { openDataTab } from "@/lib/data-tabs";
import type { IDockviewPanelProps } from "dockview-react";
import { openSqlTab } from "@/lib/sql-tabs";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { clearQueryHistory, selectExecution, setQueryHistoryMode, useSqlExecution } from "@/stores/sql-execution";
import { createSqlDraft, updateSqlDraftSql, useSqlDrafts } from "@/stores/sql-drafts";
import { QueryResultCompare } from "@/components/sql-tools/QueryResultCompare";
import type { QueryCell } from "@/services/query-protocol";
const labels: Record<string, string> = { completed: "完成", failed: "失败", cancelled: "已取消", timedOut: "已超时" };
function display(cell: QueryCell): string {
  if (cell.type === "null") return "NULL";
  if (cell.type === "blob") return `BLOB (${cell.value.length / 2} bytes) 0x${cell.value}`;
  if (cell.type === "textBytes") return `TEXT (非 UTF-8) 0x${cell.value}`;
  if (cell.type === "text" && !cell.value.length) return '""';
  return cell.value;
}
export function ResultsPanel({ containerApi }: IDockviewPanelProps) {
  const { executions, selectedId, history, historyMode } = useSqlExecution();
  const { drafts } = useSqlDrafts();
  const [statementIndex, setStatementIndex] = useState(0);
  const [openError, setOpenError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const item = selectedId ? executions[selectedId] : undefined;
  const result = item?.result;
  const statement = result?.statements[statementIndex] ?? result?.statements[0];
  const compareEntries = Object.values(executions).flatMap(execution =>
    execution.result?.statements.filter(item => item.columns.length > 0).map(item => ({
      id: JSON.stringify([execution.draftId, item.index]),
      label: `${drafts.find(draft => draft.id === execution.draftId)?.title ?? "Query"} #${item.index + 1}`,
      statement: item,
    })) ?? []);
  const isQueryPlan = statement && item && /^\s*EXPLAIN\s+QUERY\s+PLAN\b/i.test(item.sql) &&
    statement.columns.join(",").toLowerCase() === "id,parent,notused,detail";
  const planParents = new Map(isQueryPlan ? statement.rows.filter(row => row.length === 4).map(row => [display(row[0]), display(row[1])]) : []);
  const planDepth = (id: string) => {
    let depth = 0;
    while (depth < 12 && planParents.has(id)) {
      const parent = planParents.get(id);
      if (!parent || parent === id || !planParents.has(parent)) break;
      id = parent;
      depth++;
    }
    return depth;
  };
  return (
    <section className="flex h-full min-h-0 flex-col overflow-auto bg-background p-3 text-xs" aria-label="SQL 执行结果">
      <div className="flex flex-wrap items-center gap-2 pb-2">
        <label>查询结果 <select aria-label="结果所属查询" className="rounded border bg-background p-1" value={selectedId ?? ""} onChange={e => { selectExecution(e.target.value); setStatementIndex(0); }}>
          {!selectedId && <option value="">暂无执行</option>}
          {Object.values(executions).map(e => <option key={e.draftId} value={e.draftId}>{drafts.find(d => d.id === e.draftId)?.title ?? "已关闭的查询"} · {e.connectionId}</option>)}
        </select></label>
        {item?.running && <span role="status">{item.cancelRequested ? "正在取消…" : "正在执行…"}</span>}
        {result && <span role="status">{labels[result.status]} · {result.elapsedMs} ms · {result.statements.length} 条语句完成</span>}
      </div>
      {item?.error && <p role="alert" className="text-destructive">{item.error}；执行结果可能未知，请检查数据库状态。</p>}
      {result?.error && <p role="alert" className="whitespace-pre-wrap break-all text-destructive">第 {result.error.statementIndex + 1} 条语句：{result.error.message}</p>}
      {result?.transactionOpen && <p className="text-amber-600">此连接有未提交事务，请执行 COMMIT 或 ROLLBACK；关闭连接将回滚。</p>}
      {result?.rolledBack && <p>发生错误时仍打开的事务已回滚。</p>}
      {result && <p className="my-1 text-muted-foreground">已提交的写入不会因后续错误或取消而撤销。预览只读，每条最多 200 行。执行前可启用“保留完整结果”。</p>}
      {openError && <p role="alert" className="text-destructive">{openError}</p>}
      {statement && <>
        <label>语句 <select aria-label="语句结果" className="rounded border bg-background p-1" value={statement.index} onChange={e => setStatementIndex(Number(e.target.value))}>
          {result?.statements.map(s => <option key={s.index} value={s.index}>#{s.index + 1} · {s.rows.length} 行预览 · 影响 {s.affectedRows} 行</option>)}
        </select></label>
        {statement.fullResult && item && <Button size="xs" variant="outline" className="my-1 w-fit" onClick={() => {
          if (!statement.fullResult) return;
          setOpenError(null);
          try {
            openDataTab(containerApi, { kind: "query", connectionId: item.connectionId, info: statement.fullResult },
              `${drafts.find(draft => draft.id === item.draftId)?.title ?? "Query"} · #${statement.index + 1}`);
          } catch (error) {
            setOpenError(error instanceof Error ? error.message : "无法打开结果标签");
          }
        }}>打开数据标签 · {statement.fullResult.rowCount} 行</Button>}
        {statement.fullResultError && <p className="text-amber-600">{statement.fullResultError}</p>}
        {statement.truncated && <p className="text-amber-600">结果已达到预览上限。</p>}
        {isQueryPlan && <details open className="my-2 rounded border p-2">
          <summary className="cursor-pointer font-medium">SQLite 查询计划</summary>
          <ul className="mt-2 space-y-1 font-mono">
            {statement.rows.filter(row => row.length === 4).map((row, index) => <li key={index} className="break-words"
              style={{ paddingInlineStart: planDepth(display(row[0])) * 14 }}>{display(row[3])}</li>)}
          </ul>
        </details>}
        {!!statement.columns.length && !isQueryPlan && <div className="my-2 max-h-72 overflow-auto border"><table className="w-full border-collapse text-left">
          <thead className="sticky top-0 bg-card"><tr>{statement.columns.map((name, i) => <th key={i} className="border p-1">{name}</th>)}</tr></thead>
          <tbody>{statement.rows.map((row, i) => <tr key={i}>{row.map((cell, j) => <td key={j} title={display(cell)} className="max-w-80 truncate border p-1 font-mono">{display(cell)}</td>)}</tr>)}</tbody>
        </table></div>}
      </>}
      {!item && <p className="py-4 text-muted-foreground">在 SQL 标签绑定连接后，按 Ctrl/Cmd+Enter 执行。</p>}
      {compareEntries.length > 1 && <QueryResultCompare entries={compareEntries} />}
      <details className="mt-3 border-t pt-2"><summary>查询历史（最多 50 条）</summary>
        <label className="mr-2">记录方式 <select className="rounded border bg-background p-1" value={historyMode ?? "session"}
          onChange={event => {
            const value = event.target.value;
            if (value === "disabled" || value === "session" || value === "metadata") setQueryHistoryMode(value);
          }}>
          <option value="disabled">停用并清空</option><option value="session">本次会话</option>
          <option value="metadata">本地保留执行摘要</option>
        </select></label>
        {historyMode === "metadata" && <p className="text-muted-foreground">本地摘要只保留时间、状态、耗时和语句数。</p>}
        <Button size="sm" variant="ghost" disabled={!history.length} onClick={clearQueryHistory}>清空历史</Button>
        {notice && <p role="status">{notice}</p>}
        {history.map((entry, i) => <div key={`${entry.time}-${i}`} className="flex items-center gap-2 border-t py-1">

          <span>{new Date(entry.time).toLocaleString()} · {labels[entry.status]}
            {entry.elapsedMs !== undefined && ` · ${entry.elapsedMs} ms`}
            {entry.statementCount !== undefined && ` · ${entry.statementCount} 条语句`}
          </span>
          <code className="min-w-0 flex-1 truncate" title={entry.sql}>{entry.sql}</code>
          <Button size="sm" variant="outline" disabled={!entry.sql} onClick={() => {
            try { const draft = createSqlDraft(null); updateSqlDraftSql(draft.id, entry.sql); openSqlTab(containerApi, draft); setNotice(`已恢复到 ${draft.title}，请选择目标连接；尚未执行。`); }
            catch (error) { setNotice(error instanceof Error ? error.message : "无法恢复草稿"); }
          }}>恢复草稿</Button>
        </div>)}
      </details>
    </section>
  );
}
