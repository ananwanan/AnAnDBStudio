import { Button } from "@/components/ui/button";
import type { ToolTask } from "@/services/tool-protocol";

export function taskActive(task: ToolTask) {
  return task.status === "running" || task.status === "queued";
}

const labels: Record<ToolTask["status"], string> = {
  queued: "排队", running: "运行中", completed: "完成", failed: "失败", cancelled: "已取消", timedOut: "超时",
};
const names: Record<ToolTask["kind"], string> = {
  maintenance: "数据库维护", backup: "备份", restore: "恢复", dump: "SQL 导出",
  importSql: "SQL 导入", exportRecords: "导出", importRecords: "导入", preview: "导入预览",
};

export function ToolHistory({ tasks, onCancel }: { tasks: ToolTask[]; onCancel: (id: string) => void }) {
  return (
    <section aria-label="后台任务" className="space-y-2">
      <h3 className="font-medium">后台任务</h3>
      {tasks.length === 0 && <p className="text-muted-foreground">暂无任务</p>}
      {tasks.map(task => (
        <details key={task.id} className="rounded border p-2" open={task.kind === "preview" || undefined}>
          <summary className="cursor-pointer">{names[task.kind]} #{task.id} · {labels[task.status]}</summary>
          {taskActive(task) && <div className="flex items-center gap-2 py-1">
            {task.total !== null && task.total > 0
              ? <progress aria-label="任务进度" value={task.processed} max={task.total} />
              : <progress aria-label="任务进行中" />}
            <span>{task.processed} {task.unit}</span>
            <Button size="xs" variant="outline" onClick={() => onCancel(task.id)}>取消任务</Button>
          </div>}
          {task.error && <p role="alert" className="mt-2 text-destructive">
            {task.error.message}
            {task.error.row !== null && ` · 记录/语句 ${task.error.row}`}
            {task.error.byteOffset !== null && ` · 字节位置 ${task.error.byteOffset}`}
          </p>}
          {task.output && <div className="space-y-1 pt-1">
            <p>处理 {task.output.rows} 项{task.output.skipped > 0 ? `，跳过或省略 ${task.output.skipped} 项` : ""}</p>
            {task.output.details.length > 0 && <div className="overflow-auto">
              <table className="border-collapse text-left">
                <thead><tr>{task.output.columns.map((name, index) => <th className="border p-1" key={index}>{name}</th>)}</tr></thead>
                <tbody>{task.output.details.map((row, index) => <tr key={index}>
                  {row.map((value, column) => <td className="max-w-80 border p-1 break-words" key={column}>{value}</td>)}
                </tr>)}</tbody>
              </table>
            </div>}
          </div>}
        </details>
      ))}
    </section>
  );
}
