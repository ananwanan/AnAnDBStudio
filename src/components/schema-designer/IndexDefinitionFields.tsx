import { Button } from "@/components/ui/button";
import type { SqliteIndexDraft, SqliteSchemaObject } from "@/services/ipc-contract";

const field = "min-w-0 rounded border bg-background px-2 py-1";

export function IndexDefinitionFields({ draft, tables, onChange }: {
  draft: SqliteIndexDraft;
  tables: readonly SqliteSchemaObject[];
  onChange: (draft: SqliteIndexDraft) => void;
}) {
  const columns = tables.find(table => table.name === draft.table)?.columns ?? [];
  function changeTerm(position: number, term: SqliteIndexDraft["terms"][number]) {
    onChange({ ...draft, terms: draft.terms.map((value, index) => index === position ? term : value) });
  }
  return <div className="space-y-2">
    <label className="flex items-center gap-2">所属表
      <select className={field} value={draft.table} onChange={event => onChange({
        ...draft, table: event.target.value, terms: draft.terms.map(term => "column" in term ? { ...term, column: "" } : term),
      })}>
        <option value="">选择表</option>
        {tables.map(table => <option key={table.name} value={table.name}>{table.name}</option>)}
      </select>
    </label>
    {draft.terms.map((term, position) => <div key={position} className="flex flex-wrap items-center gap-2">
      <select className={field} aria-label={`索引项 ${position + 1} 类型`} value={"column" in term ? "column" : "expression"}
        onChange={event => changeTerm(position, event.target.value === "column"
          ? { column: "", descending: term.descending } : { expression: "", descending: term.descending })}>
        <option value="column">字段</option><option value="expression">表达式</option>
      </select>
      {"column" in term ? <select className={field} aria-label={`索引项 ${position + 1} 字段`} value={term.column}
        onChange={event => changeTerm(position, { ...term, column: event.target.value })}>
        <option value="">选择字段</option>
        {columns.map(column => <option key={column.cid} value={column.name}>{column.name}</option>)}
      </select> : <input className={field} aria-label={`索引项 ${position + 1} 表达式`} value={term.expression} maxLength={4096}
        onChange={event => changeTerm(position, { ...term, expression: event.target.value })} />}
      <select className={field} aria-label={`索引项 ${position + 1} 排序方向`} value={term.descending ? "desc" : "asc"}
        onChange={event => changeTerm(position, { ...term, descending: event.target.value === "desc" })}>
        <option value="asc">ASC</option><option value="desc">DESC</option>
      </select>
      <Button size="xs" variant="ghost" disabled={draft.terms.length <= 1}
        onClick={() => onChange({ ...draft, terms: draft.terms.filter((_, index) => index !== position) })}>移除索引项</Button>
    </div>)}
    <Button size="xs" variant="outline" disabled={draft.terms.length >= 256}
      onClick={() => onChange({ ...draft, terms: [...draft.terms, { column: "", descending: false }] })}>添加索引项</Button>
    <label className="inline-flex items-center gap-1 px-3"><input type="checkbox" checked={draft.unique}
      onChange={event => onChange({ ...draft, unique: event.target.checked })} /> UNIQUE</label>
    <label className="flex flex-wrap items-center gap-2">部分索引谓词
      <input className={field} maxLength={4096} value={draft.predicate ?? ""}
        onChange={event => onChange({ ...draft, predicate: event.target.value || undefined })} />
    </label>
  </div>;
}
