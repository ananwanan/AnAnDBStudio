import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { openSqliteSchemaDesigner } from "@/components/schema-designer/SchemaDesignerPanel";
import { useWorkbenchText } from "@/i18n/workbench";
import type { DockApi } from "@/lib/dock-layout";
import { openWorkbenchPanel, type WorkbenchPanelId } from "@/lib/workbench-panels";
import { refreshSqliteSchema, selectSqliteConnection, useSqliteWorkspace } from "@/stores/sqlite-workspace";
import { setWorkbenchPreferences, useWorkbenchPreferences } from "@/stores/workbench-preferences";

interface Props {
  api: DockApi;
  onClose: () => void;
  onNewConnection: () => void;
  onNewQuery: () => void;
}

interface Item {
  id: string;
  title: string;
  detail?: string;
  action: () => void;
}

export function CommandPalette({ api, onClose, onNewConnection, onNewQuery }: Props) {
  const text = useWorkbenchText();
  const { connections, schemas } = useSqliteWorkspace();
  const preferences = useWorkbenchPreferences();
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [search, setSearch] = useState("");
  const [active, setActive] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    input.current?.focus();
    return () => { if (element?.open) element.close(); };
  }, []);

  useEffect(() => {
    for (const connection of connections) {
      if (!schemas[connection.id]) void refreshSqliteSchema(connection.id);
    }
  }, [connections, schemas]);

  const panels: { id: WorkbenchPanelId; title: string }[] = [
    { id: "explorer", title: text.explorer }, { id: "welcome", title: text.welcome },
    { id: "results", title: text.results }, { id: "er-diagram", title: text.erDiagram },
    { id: "schema-compare", title: text.schemaCompare }, { id: "activity", title: text.activity },
  ];
  const items: Item[] = [
    { id: "new-connection", title: text.newConnection, action: onNewConnection },
    { id: "new-query", title: text.query, action: onNewQuery },
    ...panels.map(panel => ({
      id: panel.id, title: panel.title, action: () => openWorkbenchPanel(api, panel.id),
    })),
  ];
  const term = search.trim().toLowerCase();
  const matches = items.filter(item => item.title.toLowerCase().includes(term) || item.id.includes(term));
  if (term) {
    for (const connection of connections) {
      const schema = schemas[connection.id];
      if (schema?.status !== "ready") continue;
      const label = connection.path.split(/[/\\]/).pop() || "SQLite";
      for (const object of schema.snapshot.objects) {
        if (matches.length >= 100) break;
        if (object.name.toLowerCase().startsWith("sqlite_") || !object.ddl ||
          !`${label}.${schema.snapshot.schema}.${object.name} ${object.kind}`.toLowerCase().includes(term)) continue;
        matches.push({
          id: JSON.stringify([connection.id, object.kind, object.name]),
          title: object.name,
          detail: `${label} · ${object.kind}`,
          action: () => {
            selectSqliteConnection(connection.id);
            openSqliteSchemaDesigner(api, connection.id, { kind: object.kind, name: object.name });
          },
        });
      }
    }
  }

  function activate(item: Item) {
    try {
      item.action();
      onClose();
    } catch (error) {
      setFailure(error instanceof Error ? error.message : String(error));
    }
  }

  return <dialog ref={dialog} aria-label={text.palette}
    className="fixed inset-0 m-auto max-h-[75dvh] w-[min(90vw,38rem)] rounded-lg border bg-card p-4 text-card-foreground shadow-lg backdrop:bg-black/40"
    onCancel={event => { event.preventDefault(); onClose(); }}>
    <div className="flex items-center justify-between gap-2">
      <h2 className="text-sm font-semibold">{text.palette}</h2>
      <div className="flex items-center gap-1">
        <Button variant="ghost" size="sm" aria-expanded={settingsOpen} onClick={() => setSettingsOpen(value => !value)}>{text.settings}</Button>
        <Button variant="ghost" size="sm" onClick={onClose}>{text.close}</Button>
      </div>
    </div>
    {settingsOpen && <div className="mb-2 flex flex-wrap items-center gap-3 border-y py-2 text-xs">
      <label className="flex items-center gap-1">{text.language}
        <select className="rounded border bg-background p-1" value={preferences.language} onChange={event => {
          if (!setWorkbenchPreferences({ language: event.target.value === "en" ? "en" : "zh-CN" })) setFailure(text.settingsWriteFailed);
          document.documentElement.lang = event.target.value;
        }}><option value="zh-CN">简体中文</option><option value="en">English</option></select>
      </label>
      <label className="flex items-center gap-1">{text.shortcut}
        <select className="rounded border bg-background p-1" value={preferences.commandShortcut} onChange={event => {
          const commandShortcut = event.target.value;
          if (commandShortcut === "shift-p" || commandShortcut === "k" || commandShortcut === "disabled") {
            if (!setWorkbenchPreferences({ commandShortcut })) setFailure(text.settingsWriteFailed);
          }
        }}>
          <option value="shift-p">Ctrl/Cmd+Shift+P</option><option value="k">Ctrl/Cmd+K</option><option value="disabled">{text.disabled}</option>
        </select>
      </label>
    </div>}
    <input ref={input} type="search" value={search} placeholder={text.search} aria-label={text.search}
      className="w-full rounded border bg-background px-2 py-1 text-sm"
      onChange={event => { setSearch(event.target.value); setActive(0); }}
      onKeyDown={event => {
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          if (!matches.length) return;
          const delta = event.key === "ArrowDown" ? 1 : -1;
          const next = (active + delta + matches.length) % matches.length;
          setActive(next);
          dialog.current?.querySelector(`[data-palette-index="${next}"]`)?.scrollIntoView({ block: "nearest" });
        } else if (event.key === "Enter" && matches[active]) {
          event.preventDefault();
          activate(matches[active]);
        }
      }} />
    {failure && <p role="alert" className="mt-2 text-xs text-destructive">{failure}</p>}
    {matches.length ? <ul className="mt-2 max-h-[46dvh] overflow-y-auto">
      {matches.map((item, index) => <li key={item.id}>
        <button type="button" data-palette-index={index} onClick={() => activate(item)} onMouseEnter={() => setActive(index)}
          className={`flex w-full items-center gap-3 rounded px-2 py-1 text-left text-sm ${index === active ? "bg-accent text-accent-foreground" : ""}`}>
          <span className="min-w-0 truncate">{item.title}</span>
          {item.detail && <span className="ml-auto truncate text-xs text-muted-foreground">{item.detail}</span>}
        </button>
      </li>)}
    </ul> : <p className="p-2 text-xs text-muted-foreground">{text.noMatch}</p>}
  </dialog>;
}
