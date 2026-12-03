import { useState } from "react";
import { ToolHistory } from "@/components/sqlite-tools/ToolHistory";
import { cancelTool } from "@/services/sqlite-tools";
import { useSqliteToolTasks } from "@/stores/sqlite-tool-tasks";
import { useRemoteConnections } from "@/stores/remote-workspace";
import { Button } from "@/components/ui/button";
import { useWorkbenchText } from "@/i18n/workbench";
import { refreshSqliteSchema, useSqliteWorkspace } from "@/stores/sqlite-workspace";
import { cancelExecution, selectExecution, useSqlExecution } from "@/stores/sql-execution";
import { useSqlDrafts } from "@/stores/sql-drafts";
import { openWorkbenchPanel } from "@/lib/workbench-panels";
import type { IDockviewPanelProps } from "dockview-react";

export function ActivityPanel({ containerApi }: IDockviewPanelProps) {
  const text = useWorkbenchText();
  const { connections, schemas, closingIds } = useSqliteWorkspace();
  const { executions } = useSqlExecution();
  const { drafts } = useSqlDrafts();
  const remotes = useRemoteConnections();
  const { tasks, error: toolError } = useSqliteToolTasks();
  const [cancelError, setCancelError] = useState("");

  return <section aria-label={text.activity} className="h-full overflow-auto bg-background p-3 text-sm">
    <div className="space-y-2">
      <h2 className="font-semibold">连接状态</h2>
      {connections.length === 0 && remotes.length === 0 && <p className="text-xs text-muted-foreground">当前没有打开的连接。</p>}
      {connections.map(connection => {
        const state = schemas[connection.id];
        const closing = closingIds.includes(connection.id);
        return <div key={connection.id} className="space-y-1 rounded border p-2">
          <div className="flex flex-wrap items-center gap-2">
            <span className="max-w-80 truncate" title={connection.path}>{connection.path.split(/[/\\]/).pop() || connection.path}</span>
            <span className="text-xs text-muted-foreground">
              {closing ? "正在关闭" : connection.readOnly ? "已打开 · 只读" : "已打开 · 读写"}
            </span>
            <Button size="xs" variant="outline" disabled={closing || state?.status === "loading"}
              onClick={() => void refreshSqliteSchema(connection.id)}>刷新结构</Button>
          </div>
          {state?.status === "loading" && <p className="text-xs">正在读取结构…</p>}
          {state?.status === "error" && <details className="text-xs text-destructive">
            <summary className="cursor-pointer">读取结构失败</summary>
            <p className="break-words py-1">{state.message}</p>
          </details>}
        </div>;
      })}
      {remotes.map(connection => <div key={connection.id} className="rounded border p-2">
        <span>{connection.info.database} · {connection.config.host} · {connection.info.dialect}</span>
        <span className="ml-2 text-xs text-muted-foreground">{connection.connected ? "已连接" : "已断开"}</span>
      </div>)}
    </div>
    <div className="mt-4 space-y-2 border-t pt-3 text-xs">
      {(toolError || cancelError) && <p role="alert" className="text-destructive">{toolError || cancelError}</p>}
      <ToolHistory tasks={tasks} onCancel={id => {
        setCancelError("");
        void cancelTool(id).catch(failure => setCancelError(failure instanceof Error ? failure.message : "无法取消任务。"));
      }} />
    </div>
    <div className="mt-4 space-y-2">
      <h2 className="font-semibold">查询活动</h2>
      {Object.keys(executions).length === 0 && <p className="text-xs text-muted-foreground">本次会话暂无查询结果。</p>}
      {Object.values(executions).reverse().map(execution => {
        const message = execution.error || execution.result?.error?.message;
        const title = drafts.find(draft => draft.id === execution.draftId)?.title ?? "Query";
        return <div className="space-y-1 rounded border p-2" key={execution.draftId}>
          <div className="flex flex-wrap items-center gap-2">
            <span className="font-medium">{title}</span>
            <span className="text-xs text-muted-foreground">
              {execution.running ? execution.cancelRequested ? "正在取消" : "正在执行" :
                execution.result ? `${execution.result.status} · ${execution.result.elapsedMs} ms` : "执行失败"}
            </span>
            <Button size="xs" variant="outline" onClick={() => {
              selectExecution(execution.draftId);
              openWorkbenchPanel(containerApi, "results");
            }}>查看结果</Button>
            {execution.running && <Button size="xs" variant="ghost" disabled={execution.cancelRequested}
              onClick={() => void cancelExecution(execution.draftId)}>取消</Button>}
          </div>
          {message && <details className="break-words text-xs text-destructive">
            <summary className="cursor-pointer">错误详情</summary>
            <p className="whitespace-pre-wrap py-1">{message}</p>
          </details>}
        </div>;
      })}
    </div>
  </section>;
}
