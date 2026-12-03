import { Button } from "@/components/ui/button";
import { useSqliteText } from "@/i18n/sqlite";
import type { ToolTask } from "@/services/tool-protocol";
import { taskActive } from "@/stores/sqlite-tool-tasks";

export function ToolHistory({ tasks, onCancel }: { tasks: ToolTask[]; onCancel: (id: string) => void }) {
  const { history: text, jobKind, jobStatus } = useSqliteText();
  return (
    <section aria-label={text.title} className="space-y-2">
      <h3 className="font-medium">{text.title}</h3>
      {tasks.length === 0 && <p className="text-muted-foreground">{text.empty}</p>}
      {tasks.map(task => (
        <details key={task.id} className="rounded border p-2" open={task.kind === "preview" || undefined}>
          <summary className="cursor-pointer">{jobKind[task.kind]} #{task.id} · {jobStatus[task.status]}</summary>
          {taskActive(task) && <div className="flex items-center gap-2 py-1">
            {task.total !== null && task.total > 0
              ? <progress aria-label={text.progress} value={task.processed} max={task.total} />
              : <progress aria-label={text.inProgress} />}
            <span>{task.processed} {task.unit === "rows" || task.unit === "bytes" || task.unit === "pages" ? text[task.unit] : task.unit}</span>
            <Button size="xs" variant="outline" onClick={() => onCancel(task.id)}>{text.cancel}</Button>
          </div>}
          {task.error && <p role="alert" className="mt-2 text-destructive">
            {task.error.message}
            {task.error.row !== null && ` · ${text.record} ${task.error.row}`}
            {task.error.byteOffset !== null && ` · ${text.offset} ${task.error.byteOffset}`}
          </p>}
          {task.output && <div className="space-y-1 pt-1">
            <p>{text.processed} {task.output.rows}{task.output.skipped > 0 && ` · ${text.skipped} ${task.output.skipped}`}</p>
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
