import { useEffect, useState } from "react";
import type { IDockviewPanelProps } from "dockview-react";
import { useSqliteText } from "@/i18n/sqlite";
import { Button } from "@/components/ui/button";
import { protectEdits } from "@/lib/edit-lifecycle";
import { cancelTool, selectToolFile, startTool } from "@/services/sqlite-tools";
import type { Conflict, DumpMode, Encoding, Escape, FileKind, Maintenance, Quote, RecordFormat, ToolFile, ToolRequest } from "@/services/tool-protocol";
import { useSqliteWorkspace } from "@/stores/sqlite-workspace";
import { taskActive, useSqliteToolTasks, watchSqliteTool } from "@/stores/sqlite-tool-tasks";
import type { ExportSource } from "./open-tools";
import { ToolHistory } from "./ToolHistory";

type Action = "maintenance" | "backup" | "restore" | "dump" | "importSql" | "exportTable" | "exportResult" | "importRecords";
const writes = new Set<Maintenance>(["vacuum", "analyze", "optimize"]);
const formats: Record<RecordFormat, string> = { csv: "CSV", tsv: "TSV", json: "JSON Array", jsonLines: "JSON Lines" };
const fieldClass = "rounded border bg-background px-2 py-1";

function operationWrites(action: Action, operation: Maintenance) {
  return ["restore", "importSql", "importRecords"].includes(action) || (action === "maintenance" && writes.has(operation));
}

export function SqliteToolsPanel({ api, params }: IDockviewPanelProps<{ connectionId?: string; source?: ExportSource }>) {
  const labels = useSqliteText();
  const tab = labels.tools.tab;
  useEffect(() => { api.setTitle(tab); }, [api, tab]);
  const connectionId = params?.connectionId;
  const source = params?.source;
  return <ToolsForm key={JSON.stringify([connectionId, source])} connectionId={connectionId} source={source} labels={labels} />;
}

function ToolsForm({ connectionId, source, labels }: {
  connectionId?: string;
  source?: ExportSource;
  labels: ReturnType<typeof useSqliteText>;
}) {
  const { tools: text, actions, maintenance } = labels;
  const workspace = useSqliteWorkspace();
  const connection = workspace.connections.find(connection => connection.id === connectionId);
  const schema = connectionId ? workspace.schemas[connectionId] : undefined;
  const tables = schema?.status === "ready" ? schema.snapshot.objects.filter(object =>
    object.kind === "table" && object.tableOptions?.tableType === "table" && !object.name.toLowerCase().startsWith("sqlite_")) : [];
  const [action, setAction] = useState<Action>(source?.kind === "result" ? "exportResult" : source?.kind === "table" ? "exportTable" : "maintenance");
  const [operation, setOperation] = useState<Maintenance>("statistics");
  const [format, setFormat] = useState<RecordFormat>("csv");
  const [encoding, setEncoding] = useState<Encoding>("utf8");
  const [header, setHeader] = useState(true);
  const [safe, setSafe] = useState(true);
  const [delimiter, setDelimiter] = useState("");
  const [quote, setQuote] = useState<Quote>("double");
  const [escape, setEscape] = useState<Escape>("doubleQuote");
  const [nullToken, setNullToken] = useState("\\N");
  const [tableName, setTableName] = useState(source?.kind === "table" ? source.table.table : "");
  const [projection, setProjection] = useState<number[]>([]);
  const [dumpTables, setDumpTables] = useState<string[]>([]);
  const [mapping, setMapping] = useState<string[]>([]);
  const [dumpMode, setDumpMode] = useState<DumpMode>("all");
  const [conflict, setConflict] = useState<Conflict>("abort");
  const [timeoutSeconds, setTimeoutSeconds] = useState(300);
  const [file, setFile] = useState<ToolFile | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const { tasks, error: historyError } = useSqliteToolTasks();
  const [previewJob, setPreviewJob] = useState("");
  const [confirmed, setConfirmed] = useState(false);
  const preview = tasks.find(task => task.id === previewJob && task.status === "completed")?.output;
  const active = tasks.some(task => task.connectionId === connectionId && taskActive(task));
  const currentTable = tables.find(table => table.name === tableName);
  const tableColumns = source?.kind === "table" && source.table.table === tableName
    ? source.columns : currentTable?.columns.map(column => column.name) ?? [];
  const exporting = action === "exportTable" || action === "exportResult";
  const importing = action === "importRecords";
  const fileKind: FileKind | null = exporting || importing ? format
    : action === "dump" || action === "importSql" ? "sql"
    : action === "backup" || action === "restore" ? "database" : null;
  const delimited = format === "csv" || format === "tsv";
  const input = importing || action === "restore" || action === "importSql";
  const writing = operationWrites(action, operation);

  function resetPreview() {
    setMapping([]);
    setPreviewJob("");
    setConfirmed(false);
  }

  async function pick() {
    if (!fileKind) return;
    setPending(true);
    setError("");
    try {
      const selected = await selectToolFile(input ? "input" : "output", fileKind);
      if (selected) { setFile(selected); resetPreview(); }
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : text.pickerError);
    } finally {
      setPending(false);
    }
  }

  function request(previewOnly: boolean): ToolRequest | undefined {
    if (action === "maintenance") return { kind: action, operation };
    if (!file) return undefined;
    const options = {
      format, encoding: delimited ? encoding : "utf8" as const, nullToken, header, spreadsheetSafe: exporting && safe, quote, escape,
      ...(delimited && delimiter ? { delimiter } : {}),
    };
    const fileId = file.id;
    switch (action) {
      case "backup":
      case "restore":
      case "importSql": return { kind: action, file: fileId };
      case "dump": return { kind: action, file: fileId, tables: dumpTables, mode: dumpMode };
      case "exportTable": return { kind: action, file: fileId, columns: projection, options,
        table: source?.kind === "table" && source.table.table === tableName ? source.table :
          { table: tableName, schema: "main", filter: null, sort: null } };
      case "exportResult": return source?.kind === "result" ? { kind: action, file: fileId, options, columns: projection, sessionId: source.sessionId } : undefined;
      case "importRecords": return { kind: action, file: fileId, table: tableName, columns: mapping, options, conflict, preview: previewOnly };
    }
  }

  async function start(previewOnly = false) {
    const payload = request(previewOnly);
    if (!payload || !connection) return;
    setPending(true);
    setError("");
    try {
      if (!previewOnly && writing && !confirmed) return;
      if (!previewOnly && (action === "restore" || action === "importSql") &&
        !await protectEdits(text.leavePrompt, guard => guard.connectionId === connection.id)) return;
      const id = await startTool(connection.id, payload, timeoutSeconds * 1000, confirmed);
      if (previewOnly) setPreviewJob(id);
      watchSqliteTool(id);
      setConfirmed(false);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : text.startError);
    } finally { setPending(false); }
  }

  return (
    <section className="flex h-full flex-col gap-4 overflow-auto bg-background p-4 text-sm" aria-label={text.tab}>
      <h2 className="font-semibold">{text.title}</h2>
      {connection ? <fieldset disabled={pending || active} className="grid gap-3 rounded border p-3">
        <div className="flex flex-wrap items-center gap-3">
          <label>{text.operation} <select className={fieldClass} value={action} onChange={event => {
            setAction(event.target.value as Action); setFile(null); setProjection([]); resetPreview();
          }}>
            {Object.entries(actions).filter(([key]) => (key !== "exportResult" || source?.kind === "result") &&
              (!connection.readOnly || !["restore", "importSql", "importRecords"].includes(key)))
              .map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select></label>
          <label>{text.timeout} <input className={`${fieldClass} w-24`} type="number" min={1} max={3600} value={timeoutSeconds}
            onChange={event => setTimeoutSeconds(Number(event.target.value))} /></label>
          {action === "maintenance" && <label>{text.maintenanceOperation} <select className={fieldClass} value={operation} onChange={event => {
            setOperation(event.target.value as Maintenance); setConfirmed(false);
          }}>
            {Object.entries(maintenance).filter(([key]) => !connection.readOnly || !writes.has(key as Maintenance))
              .map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select></label>}
        </div>
        {(action === "exportTable" || importing) && <label>{text.table} <select className={fieldClass} value={tableName} onChange={event => {
          setTableName(event.target.value); setProjection([]); resetPreview();
        }}>
          <option value="">{text.selectTable}</option>
          {tables.map(table => <option key={table.name} value={table.name}>{table.name}</option>)}
        </select></label>}
        {action === "dump" && <div className="grid gap-2">
          <label>{text.sqlContents} <select className={fieldClass} value={dumpMode} onChange={event => setDumpMode(event.target.value as DumpMode)}>
            <option value="all">{text.structureAndData}</option><option value="structure">{text.structureOnly}</option><option value="data">{text.dataOnly}</option>
          </select></label>
          <label>{text.tableScope} <select className={fieldClass} multiple value={dumpTables}
            onChange={event => setDumpTables([...event.target.selectedOptions].map(option => option.value))}>
            {tables.map(table => <option key={table.name} value={table.name}>{table.name}</option>)}
          </select></label>
        </div>}
        {(exporting || importing) && <div className="flex flex-wrap items-center gap-3">
          <label>{text.format} <select className={fieldClass} value={format} onChange={event => {
            setFormat(event.target.value as RecordFormat); setFile(null); resetPreview();
          }}>
            {Object.entries(formats).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select></label>
          {delimited && <>
            <label>{text.encoding} <select className={fieldClass} value={encoding} onChange={event => { setEncoding(event.target.value as Encoding); resetPreview(); }}>
              <option value="utf8">UTF-8</option><option value="utf8Bom">UTF-8 BOM</option><option value="latin1">Latin-1</option>
            </select></label>
            <label>{text.delimiter} <input className={`${fieldClass} w-16`} maxLength={1} value={delimiter}
              onChange={event => { setDelimiter(event.target.value); resetPreview(); }} /></label>
            <label>{text.quote} <select className={fieldClass} value={quote} onChange={event => { setQuote(event.target.value as Quote); resetPreview(); }}>
              <option value="double">{text.doubleQuote}</option><option value="single">{text.singleQuote}</option>
            </select></label>
            <label>{text.escape} <select className={fieldClass} value={escape} onChange={event => { setEscape(event.target.value as Escape); resetPreview(); }}>
              <option value="doubleQuote">{text.doubleQuoteEscape}</option><option value="backslash">{text.backslash}</option>
            </select></label>
            <label>{text.nullToken} <input className={`${fieldClass} w-24`} maxLength={64} value={nullToken}
              onChange={event => { setNullToken(event.target.value); resetPreview(); }} /></label>
          </>}
          <label><input type="checkbox" checked={header} onChange={event => { setHeader(event.target.checked); resetPreview(); }} /> {text.header}</label>
          {delimited && exporting && <label><input type="checkbox" checked={safe}
            onChange={event => setSafe(event.target.checked)} /> {text.spreadsheetSafe}</label>}
        </div>}
        {exporting && <label>{text.exportColumns} <select className={fieldClass} multiple value={projection.map(String)}
          onChange={event => setProjection([...event.target.selectedOptions].map(option => Number(option.value)))}>
          {(action === "exportResult" ? source?.columns ?? [] : tableColumns).map((column, index) =>
            <option key={index} value={index}>{index + 1}. {column}</option>)}
        </select></label>}
        {importing && <div className="grid gap-2">
          <label>{text.conflictPolicy} <select className={fieldClass} value={conflict}
            onChange={event => { setConflict(event.target.value as Conflict); setConfirmed(false); }}>
            <option value="abort">{text.rollback}</option><option value="ignore">{text.ignore}</option>
          </select></label>
          {preview && <div className="grid gap-2">
            {preview.columns.map((column, index) => <label key={index}>{index + 1}. {column} → <select className={fieldClass}
              value={mapping[index] === undefined ? "automatic" : mapping[index] === "" ? "skip" : `column:${mapping[index]}`} onChange={event => {
                const option = event.target.value;
                const next = preview.columns.map((name, position) => mapping[position] ?? (header
                  ? currentTable?.columns.find(item => item.name === name && item.hidden === 0)?.name ?? ""
                  : currentTable?.columns.filter(item => item.hidden === 0)[position]?.name ?? ""));
                next[index] = option === "skip" ? "" : option.slice("column:".length);
                setMapping(next);
                setConfirmed(false);
              }}>
              <option value="automatic" disabled>{text.automaticMapping}</option><option value="skip">{text.skipColumn}</option>
              {currentTable?.columns.filter(item => item.hidden === 0).map(item =>
                <option key={item.name} value={`column:${item.name}`}>{item.name}</option>)}
            </select></label>)}
          </div>}
        </div>}
        {fileKind && <div className="flex flex-wrap items-center gap-2">
          <Button type="button" size="sm" variant="outline" onClick={() => void pick()}>{input ? text.inputFile : text.outputFile}</Button>
          {file && <span className="break-all">{file.name}</span>}
          {importing && <Button type="button" size="sm" variant="outline" disabled={!file} onClick={() => void start(true)}>{text.preview}</Button>}
        </div>}
        {writing && <label><input type="checkbox" checked={confirmed} onChange={event => setConfirmed(event.target.checked)} /> {
          action === "restore" ? text.confirmRestore :
          action === "importSql" ? text.confirmSqlImport : text.confirmWrite
        }</label>}
        <div><Button type="button" size="sm" disabled={
          (fileKind !== null && !file) || (writing && (!confirmed || connection.readOnly)) ||
          ((action === "exportTable" || importing) && !tableName) || (importing && !preview) ||
          !Number.isInteger(timeoutSeconds) || timeoutSeconds < 1 || timeoutSeconds > 3600
        } onClick={() => void start()}>{text.start}</Button></div>
      </fieldset> : <p className="text-muted-foreground">{text.closed}</p>}
      {(error || historyError) && <p role="alert" className="text-destructive">{error || historyError}</p>}
      <ToolHistory tasks={tasks} onCancel={id => void cancelTool(id).catch(failure => setError(failure instanceof Error ? failure.message : text.cancelError))} />
    </section>
  );
}
