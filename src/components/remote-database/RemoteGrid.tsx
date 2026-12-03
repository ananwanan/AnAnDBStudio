import { lazy, Suspense, useCallback, useMemo } from "react";
import type { BrowseCell, ResultInfo } from "@/services/browse-protocol";
import type { RemoteColumn, RemoteValue } from "@/services/remote-protocol";

const DataGrid = lazy(() => import("@/components/data-browser/DataGrid").then(module => ({ default: module.DataGrid })));

export function browseCell(cell: RemoteValue): BrowseCell {
  switch (cell.type) {
    case "null":
      return cell;
    case "integer":
    case "real":
      return { type: cell.type, value: cell.value };
    case "binary":
      return { type: "blob", value: cell.value };
    case "opaque":
      return { type: "blob", value: cell.value };
    default:
      return { type: "text", value: String(cell.value) };
  }
}

export function RemoteGrid({ id, columns, rows, offset }: {
  id: string;
  columns: RemoteColumn[];
  rows: RemoteValue[][];
  offset: number;
}) {
  const info = useMemo<ResultInfo>(() => ({
    id, rowCount: offset + rows.length, maxPageSize: 50,
    columns: columns.map(column => column.name),
  }), [id, rows.length, columns, offset]);
  const formatted = useMemo(() => rows.map(row => row.map(browseCell)), [rows]);
  const loadPage = useCallback(async (start: number, limit: number) => ({
    rows: formatted.slice(start, start + limit),
    end: start + limit >= formatted.length,
  }), [formatted]);

  if (!columns.length) return null;
  return <Suspense fallback={<p role="status">表格载入中…</p>}>
    <DataGrid key={`${id}:${offset}`} connectionId={id} info={info} onCancel={() => {}}
      loadPage={loadPage} baseOffset={offset} pageSize={50} />
  </Suspense>;
}
