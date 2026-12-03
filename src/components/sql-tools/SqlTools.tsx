import { useState } from "react";
import { Button } from "@/components/ui/button";
import { openSqlDocument, saveWorkbenchFile } from "@/services/workbench-files";
import { removeSqlSnippet, saveSqlSnippet, toggleSnippetFavorite, useSqlSnippets } from "@/stores/sql-snippets";

interface Props {
  value: string;
  selection: { sql: string; offset: number };
  replaceValue: (sql: string) => void;
  running: boolean;
  dialect?: "sqlite" | "postgresql" | "mysql" | "mariadb";
}

export function SqlTools({ value, selection, replaceValue, running, dialect = "sqlite" }: Props) {
  const snippets = useSqlSnippets();
  const [notice, setNotice] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [name, setName] = useState("");
  const [showFavorites, setShowFavorites] = useState(false);
  const [snippetId, setSnippetId] = useState("");
  const snippet = snippets.find(item => item.id === snippetId);

  async function run(operation: () => void | Promise<void>) {
    setBusy(true);
    setFailed(false);
    setNotice(null);
    try {
      await operation();
    } catch (error) {
      setFailed(true);
      setNotice(error instanceof Error ? error.message : "SQL 工具操作失败。");
    } finally {
      setBusy(false);
    }
  }

  function replaceSelected(text: string) {
    if (selection.sql && value.slice(selection.offset, selection.offset + selection.sql.length) === selection.sql) {
      replaceValue(value.slice(0, selection.offset) + text + value.slice(selection.offset + selection.sql.length));
    } else {
      replaceValue(value.trim() ? `${value}\n${text}` : text);
    }
  }

  return <details className="shrink-0 border-b bg-card text-xs">
    <summary className="w-fit cursor-pointer px-3 py-1 font-medium">SQL 工具</summary>
    <div className="space-y-2 px-3 py-2">
      <div className="flex flex-wrap gap-2">
        <Button size="xs" variant="outline" disabled={running || busy || !value.trim()}
          onClick={() => void run(async () => {
            const selected = selection.sql && value.slice(selection.offset, selection.offset + selection.sql.length) === selection.sql;
            const source = selected ? selection.sql : value;
            if (new TextEncoder().encode(source).length > 256 * 1024) throw new Error("格式化支持的 SQL 上限为 256 KiB。");
            const { format } = await import("sql-formatter");
            const formatted = format(source, { language: dialect === "mariadb" ? "mysql" : dialect });
            if (selected) replaceSelected(formatted);
            else replaceValue(formatted);
          })}>格式化 SQL</Button>
        <Button size="xs" variant="outline" disabled={running || busy} onClick={() => {
          if (value.trim() && !window.confirm("打开文件将替换当前查询草稿。继续？")) return;
          void run(async () => {
            const contents = await openSqlDocument();
            if (contents !== null) replaceValue(contents);
          });
        }}>打开 SQL 文件</Button>
        <Button size="xs" variant="outline" disabled={busy || !value.trim()} onClick={() => void run(async () => {
          if (await saveWorkbenchFile("sql", value)) setNotice("已保存 SQL 文件。");
        })}>保存 SQL 文件</Button>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-1">片段名称
          <input className="max-w-30 rounded border bg-background p-1" value={name} maxLength={80} onChange={event => setName(event.target.value)} />
        </label>
        <Button size="xs" variant="outline" disabled={busy || !name.trim() || !value.trim()} onClick={() => {
          if (!window.confirm("片段会保存在本地工作台。请确认 SQL 中没有密码、令牌或敏感数据。")) return;
          void run(() => { saveSqlSnippet(name, selection.sql || value); setName(""); setNotice("已保存片段。"); });
        }}>保存为片段</Button>
        <label className="flex items-center gap-1"><input type="checkbox" checked={showFavorites}
          onChange={event => { setShowFavorites(event.target.checked); setSnippetId(""); }} />仅收藏</label>
        <select aria-label="SQL 片段" value={snippetId} className="max-w-40 rounded border bg-background p-1"
          onChange={event => setSnippetId(event.target.value)}>
          <option value="">选择片段</option>
          {snippets.filter(entry => !showFavorites || entry.favorite).map(entry => <option value={entry.id} key={entry.id}>
            {entry.favorite ? "★ " : ""}{entry.name}
          </option>)}
        </select>
        <Button size="xs" variant="outline" disabled={running || !snippet} onClick={() => { if (snippet) replaceSelected(snippet.sql); }}>插入</Button>
        <Button size="xs" variant="outline" disabled={busy || !snippet} onClick={() => {
          if (snippet) void run(() => {
            toggleSnippetFavorite(snippet.id);
            if (showFavorites) setSnippetId("");
          });
        }}>{snippet?.favorite ? "取消收藏" : "收藏"}</Button>
        <Button size="xs" variant="ghost" disabled={busy || !snippet} onClick={() => {
          if (snippet && window.confirm(`删除片段“${snippet.name}”？`)) {
            void run(() => { removeSqlSnippet(snippet.id); setSnippetId(""); });
          }
        }}>删除片段</Button>
      </div>
      {notice && <p role={failed ? "alert" : "status"} className={failed ? "text-destructive" : "text-muted-foreground"}>{notice}</p>}
    </div>
  </details>;
}
