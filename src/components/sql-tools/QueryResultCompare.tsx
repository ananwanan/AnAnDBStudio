import { useMemo, useState } from "react";
import type { QueryCell, StatementResult } from "@/services/query-protocol";

interface CompareEntry {
  id: string;
  label: string;
  statement: StatementResult;
}

function sameCell(left: QueryCell | undefined, right: QueryCell | undefined): boolean {
  if (left === undefined || right === undefined) return left === right;
  return left.type === right.type && (left.type === "null" || (right.type !== "null" && left.value === right.value));
}

export function compareQueryPreviews(left: StatementResult, right: StatementResult) {
  const columnCount = Math.max(left.columns.length, right.columns.length);
  const rowCount = Math.max(left.rows.length, right.rows.length);
  const changedColumns = Array.from({ length: columnCount }, (_, index) => index)
    .filter(index => left.columns[index] !== right.columns[index]);
  let changedRows = 0;
  let changedCells = 0;
  const firstChanges: { row: number; column: number; left: QueryCell | undefined; right: QueryCell | undefined }[] = [];
  for (let row = 0; row < rowCount; row++) {
    const leftRow = left.rows[row] ?? [];
    const rightRow = right.rows[row] ?? [];
    let differentRow = leftRow.length !== rightRow.length;
    for (let column = 0; column < Math.max(leftRow.length, rightRow.length); column++) {
      if (sameCell(leftRow[column], rightRow[column])) continue;
      differentRow = true;
      changedCells++;
      if (firstChanges.length < 50) firstChanges.push({ row, column, left: leftRow[column], right: rightRow[column] });
    }
    if (differentRow) changedRows++;
  }
  return { changedColumns, changedRows, changedCells, firstChanges };
}

function value(cell: QueryCell | undefined) {
  if (!cell) return "—";
  if (cell.type === "null") return "NULL";
  const preview = cell.value.length > 200 ? `${cell.value.slice(0, 200)}…` : cell.value;
  return `${cell.type}: ${preview}`;
}

export function QueryResultCompare({ entries }: { entries: readonly CompareEntry[] }) {
  const [leftId, setLeftId] = useState("");
  const [rightId, setRightId] = useState("");
  const left = entries.find(item => item.id === leftId);
  const right = entries.find(item => item.id === rightId);
  const diff = useMemo(() => left && right ? compareQueryPreviews(left.statement, right.statement) : null, [left, right]);
  const options = entries.map(entry => <option key={entry.id} value={entry.id}>{entry.label}</option>);
  return <details className="mt-2 border-t pt-2">
    <summary className="cursor-pointer">比较查询结果预览</summary>
    <div className="flex flex-wrap gap-2 py-2">
      <label>左侧结果 <select value={leftId} onChange={event => setLeftId(event.target.value)} className="rounded border bg-background p-1">
        <option value="">请选择</option>{options}
      </select></label>
      <label>右侧结果 <select value={rightId} onChange={event => setRightId(event.target.value)} className="rounded border bg-background p-1">
        <option value="">请选择</option>{options}
      </select></label>
    </div>
    {diff && left && right && <>
      <p role="status">列名变化 {diff.changedColumns.length} · 变化行 {diff.changedRows} · 变化单元格 {diff.changedCells}</p>
      <p className="text-muted-foreground">按预览的行序与列序比较。{left.statement.truncated || right.statement.truncated ? "有结果超过预览上限。" : ""}</p>
      {diff.changedColumns.length > 0 && <p className="break-all">变化的列位置：{diff.changedColumns.map(index => index + 1).join("、")}</p>}
      {diff.firstChanges.length > 0 && <div className="max-h-50 overflow-auto rounded border">
        <table className="w-full text-left">
          <thead className="sticky top-0 bg-card"><tr><th className="p-1">行、列</th><th className="p-1">左侧</th><th className="p-1">右侧</th></tr></thead>
          <tbody>{diff.firstChanges.map(change => <tr key={`${change.row}:${change.column}`} className="border-t">
            <td className="p-1">{change.row + 1}, {change.column + 1}</td>
            <td className="max-w-72 break-words p-1 font-mono">{value(change.left)}</td>
            <td className="max-w-72 break-words p-1 font-mono">{value(change.right)}</td>
          </tr>)}</tbody>
        </table>
      </div>}
    </>}
  </details>;
}
