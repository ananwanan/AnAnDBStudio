import { useEffect, useState } from "react";
import type { IDockviewPanelProps } from "dockview-react";
import { Button } from "@/components/ui/button";
import { protectEdits, refreshConnectionTables } from "@/lib/edit-lifecycle";
import { cancelTool, listTools, selectToolFile, startTool } from "@/services/sqlite-tools";
import type { Conflict, DumpMode, Encoding, Escape, FileKind, Maintenance, Quote, RecordFormat, ToolFile, ToolRequest, ToolTask } from "@/services/tool-protocol";
import { refreshSqliteSchema, useSqliteWorkspace } from "@/stores/sqlite-workspace";
import type { ExportSource } from "./open-tools";
import { taskActive, ToolHistory } from "./ToolHistory";

type Action = "maintenance" | "backup" | "restore" | "dump" | "importSql" | "exportTable" | "exportResult" | "importRecords";
const actions: Record<Action, string> = {
  maintenance: "维护", backup: "备份", restore: "覆盖恢复", dump: "SQL 导出", importSql: "导入 SQL",
  exportTable: "导出表", exportResult: "导出查询结果", importRecords: "导入数据",
};
const operations: Record<Maintenance, string> = {
  statistics: "空间统计", integrityCheck: "完整性检查", quickCheck: "快速检查",
  foreignKeyCheck: "外键检查", vacuum: "VACUUM", analyze: "ANALYZE", optimize: "PRAGMA optimize",
};
const writes = new Set<Maintenance>(["vacuum", "analyze", "optimize"]);
const formats: Record<RecordFormat, string> = { csv: "CSV", tsv: "TSV", json: "JSON Array", jsonLines: "JSON Lines" };
const fieldClass = "rounded border bg-background px-2 py-1";

function operationWrites(action: Action, operation: Maintenance) {
  return ["restore", "importSql", "importRecords"].includes(action) || (action === "maintenance" && writes.has(operation));
}

export function SqliteToolsPanel({ params }: IDockviewPanelProps<{ connectionId?: string; source?: ExportSource }>) {
  const connectionId = params?.connectionId;
  const source = params?.source;
  return <ToolsForm key={JSON.stringify([connectionId, source])} connectionId={connectionId} source={source} />;
}

function ToolsForm({ connectionId, source }: { connectionId?: string; source?: ExportSource }) {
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
  const [tasks, setTasks] = useState<ToolTask[]>([]);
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

  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    const seen = new Set<string>();
    let initial = true;
    async function poll() {
      try {
        const snapshots = await listTools();
        if (cancelled) return;
        setTasks(snapshots);
        for (const task of snapshots) {
          if (task.status !== "completed" || seen.has(task.id)) continue;
          seen.add(task.id);
          if (!initial && ["restore", "importSql", "importRecords"].includes(task.kind)) {
            await refreshSqliteSchema(task.connectionId);
            refreshConnectionTables(task.connectionId, "");
          }
        }
        initial = false;
      } catch (failure) {
        if (!cancelled) setError(failure instanceof Error ? failure.message : "无法读取 SQLite 后台任务");
      }
      if (!cancelled) timer = setTimeout(() => void poll(), 600);
    }
    void poll();
    return () => { cancelled = true; clearTimeout(timer); };
  }, []);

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
      setError(failure instanceof Error ? failure.message : "无法选择文件");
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
        !await protectEdits("运行数据库恢复前处理未提交修改", guard => guard.connectionId === connection.id)) return;
      const id = await startTool(connection.id, payload, timeoutSeconds * 1000, confirmed);
      if (previewOnly) setPreviewJob(id);
      setTasks(await listTools());
      setConfirmed(false);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "无法启动 SQLite 任务");
    } finally { setPending(false); }
  }

  return (
    <section className="flex h-full flex-col gap-4 overflow-auto bg-background p-4 text-sm" aria-label="SQLite 工具">
      <h2 className="font-semibold">SQLite 导入、导出与维护</h2>
      {connection ? <fieldset disabled={pending || active} className="grid gap-3 rounded border p-3">
        <div className="flex flex-wrap items-center gap-3">
          <label>操作 <select className={fieldClass} value={action} onChange={event => {
            setAction(event.target.value as Action); setFile(null); setProjection([]); resetPreview();
          }}>
            {Object.entries(actions).filter(([key]) => (key !== "exportResult" || source?.kind === "result") &&
              (!connection.readOnly || !["restore", "importSql", "importRecords"].includes(key)))
              .map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select></label>
          <label>超时（秒） <input className={`${fieldClass} w-24`} type="number" min={1} max={3600} value={timeoutSeconds}
            onChange={event => setTimeoutSeconds(Number(event.target.value))} /></label>
          {action === "maintenance" && <label>维护项目 <select className={fieldClass} value={operation} onChange={event => {
            setOperation(event.target.value as Maintenance); setConfirmed(false);
          }}>
            {Object.entries(operations).filter(([key]) => !connection.readOnly || !writes.has(key as Maintenance))
              .map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select></label>}
        </div>
        {(action === "exportTable" || importing) && <label>数据表 <select className={fieldClass} value={tableName} onChange={event => {
          setTableName(event.target.value); setProjection([]); resetPreview();
        }}>
          <option value="">选择数据表</option>
          {tables.map(table => <option key={table.name} value={table.name}>{table.name}</option>)}
        </select></label>}
        {action === "dump" && <div className="grid gap-2">
          <label>SQL 内容 <select className={fieldClass} value={dumpMode} onChange={event => setDumpMode(event.target.value as DumpMode)}>
            <option value="all">结构和数据</option><option value="structure">仅结构</option><option value="data">仅数据</option>
          </select></label>
          <label>表范围（不选表示完整数据库） <select className={fieldClass} multiple value={dumpTables}
            onChange={event => setDumpTables([...event.target.selectedOptions].map(option => option.value))}>
            {tables.map(table => <option key={table.name} value={table.name}>{table.name}</option>)}
          </select></label>
        </div>}
        {(exporting || importing) && <div className="flex flex-wrap items-center gap-3">
          <label>格式 <select className={fieldClass} value={format} onChange={event => {
            setFormat(event.target.value as RecordFormat); setFile(null); resetPreview();
          }}>
            {Object.entries(formats).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select></label>
          {delimited && <>
            <label>编码 <select className={fieldClass} value={encoding} onChange={event => { setEncoding(event.target.value as Encoding); resetPreview(); }}>
              <option value="utf8">UTF-8</option><option value="utf8Bom">UTF-8 BOM</option><option value="latin1">Latin-1</option>
            </select></label>
            <label>自定义分隔符 <input className={`${fieldClass} w-16`} maxLength={1} value={delimiter}
              onChange={event => { setDelimiter(event.target.value); resetPreview(); }} /></label>
            <label>引号 <select className={fieldClass} value={quote} onChange={event => { setQuote(event.target.value as Quote); resetPreview(); }}>
              <option value="double">双引号</option><option value="single">单引号</option>
            </select></label>
            <label>转义 <select className={fieldClass} value={escape} onChange={event => { setEscape(event.target.value as Escape); resetPreview(); }}>
              <option value="doubleQuote">重复引号</option><option value="backslash">反斜杠</option>
            </select></label>
            <label>NULL 标记 <input className={`${fieldClass} w-24`} maxLength={64} value={nullToken}
              onChange={event => { setNullToken(event.target.value); resetPreview(); }} /></label>
          </>}
          <label><input type="checkbox" checked={header} onChange={event => { setHeader(event.target.checked); resetPreview(); }} /> 首行字段名</label>
          {delimited && exporting && <label><input type="checkbox" checked={safe}
            onChange={event => setSafe(event.target.checked)} /> 转义电子表格公式</label>}
        </div>}
        {exporting && <label>导出字段（不选表示全部） <select className={fieldClass} multiple value={projection.map(String)}
          onChange={event => setProjection([...event.target.selectedOptions].map(option => Number(option.value)))}>
          {(action === "exportResult" ? source?.columns ?? [] : tableColumns).map((column, index) =>
            <option key={index} value={index}>{index + 1}. {column}</option>)}
        </select></label>}
        {importing && <div className="grid gap-2">
          <label>冲突策略 <select className={fieldClass} value={conflict}
            onChange={event => { setConflict(event.target.value as Conflict); setConfirmed(false); }}>
            <option value="abort">失败即回滚</option><option value="ignore">跳过可忽略的约束冲突</option>
          </select></label>
          {preview && <div className="grid gap-2">
            {preview.columns.map((column, index) => <label key={index}>{index + 1}. {column} → <select className={fieldClass}
              value={mapping[index] ?? "__automatic__"} onChange={event => {
                const option = event.target.value;
                const next = preview.columns.map((name, position) => mapping[position] ?? (header
                  ? currentTable?.columns.find(item => item.name === name && item.hidden === 0)?.name ?? ""
                  : currentTable?.columns.filter(item => item.hidden === 0)[position]?.name ?? ""));
                next[index] = option;
                setMapping(next);
                setConfirmed(false);
              }}>
              <option value="__automatic__" disabled>自动匹配</option><option value="">跳过字段</option>
              {currentTable?.columns.filter(item => item.hidden === 0).map(item =>
                <option key={item.name} value={item.name}>{item.name}</option>)}
            </select></label>)}
          </div>}
        </div>}
        {fileKind && <div className="flex flex-wrap items-center gap-2">
          <Button type="button" size="sm" variant="outline" onClick={() => void pick()}>{input ? "选择输入文件" : "选择输出文件"}</Button>
          {file && <span className="break-all">{file.name}</span>}
          {importing && <Button type="button" size="sm" variant="outline" disabled={!file} onClick={() => void start(true)}>预览输入</Button>}
        </div>}
        {writing && <label><input type="checkbox" checked={confirmed} onChange={event => setConfirmed(event.target.checked)} /> {
          action === "restore" ? "确认使用所选备份覆盖当前数据库" :
          action === "importSql" ? "确认在当前数据库执行此 SQL 文件" : "确认此操作将写入当前数据库"
        }</label>}
        <div><Button type="button" size="sm" disabled={
          (fileKind !== null && !file) || (writing && (!confirmed || connection.readOnly)) ||
          ((action === "exportTable" || importing) && !tableName) || (importing && !preview) ||
          !Number.isInteger(timeoutSeconds) || timeoutSeconds < 1 || timeoutSeconds > 3600
        } onClick={() => void start()}>开始任务</Button></div>
      </fieldset> : <p className="text-muted-foreground">连接已关闭。可查看后台任务结果。</p>}
      {error && <p role="alert" className="text-destructive">{error}</p>}
      <ToolHistory tasks={tasks} onCancel={id => void cancelTool(id).catch(failure => setError(failure instanceof Error ? failure.message : "无法取消任务"))} />
    </section>
  );
}
