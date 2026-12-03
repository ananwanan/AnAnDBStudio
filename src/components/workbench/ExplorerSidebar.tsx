import { useRef, useState } from "react";
import {
  ChevronRight, Database, FolderTree, KeyRound, LoaderCircle,
  LockKeyhole, LockKeyholeOpen, Plus, RefreshCw, Star, Table2, Trash2,
} from "lucide-react";
import { RemoteExplorer } from "@/components/remote-database/RemoteExplorer";
import type { RemoteSchemaObject } from "@/services/remote-database";
import { useSqliteText } from "@/i18n/sqlite";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import type { SqliteSchemaObject, SqliteSchemaObjectKind } from "@/services/ipc-contract";
import {
  dismissSqliteError, refreshSqliteSchema, removeSqliteConnection,
  selectSqliteConnection, switchSqliteConnectionMode, useSqliteWorkspace,
} from "@/stores/sqlite-workspace";

import { organizeConnection, useConnectionOrganization } from "@/stores/connection-organization";

const GROUPS: readonly SqliteSchemaObjectKind[] = ["table", "view", "index", "trigger"];

function SchemaObjectNode({ object, onBrowse, onDesign, text }: {
  object: SqliteSchemaObject; onBrowse: () => void; onDesign?: () => void;
  text: ReturnType<typeof useSqliteText>["explorer"];
}) {
  const [menu, setMenu] = useState(false);
  const [showDefinition, setShowDefinition] = useState(false);
  const details = useRef<HTMLDetailsElement>(null);
  const browsable = object.kind === "table" && !object.name.toLowerCase().startsWith("sqlite_");
  const hasActions = browsable || Boolean(object.ddl);
  return (
    <div>
    <details ref={details} className="group/object pl-4">
      <summary className="flex cursor-pointer items-center gap-1 rounded px-1 py-1 text-sm hover:bg-muted"
        onDoubleClick={browsable ? onBrowse : undefined}
        onContextMenu={hasActions ? event => { event.preventDefault(); setMenu(true); } : undefined}
        onKeyDown={hasActions ? event => {
          if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
            event.preventDefault(); setMenu(true);
          }
        } : undefined}>
        <ChevronRight className="size-3.5 shrink-0 transition-transform group-open/object:rotate-90" />
        <Table2 className="size-3.5 shrink-0 text-muted-foreground" />
        <span className="min-w-0 truncate" title={object.name}>{object.name}</span>
      </summary>
      <div className="pl-6 text-xs text-muted-foreground">
        {object.columns.length === 0 ? (
          <div className="py-1">{object.kind === "index" || object.kind === "trigger" ? `${text.owningTable} · ${object.tableName}` : text.noColumns}</div>
        ) : object.columns.map((column) => (
          <div key={`${column.cid}:${column.name}`} className="flex flex-wrap items-center gap-1 py-1" title={column.defaultSql === null ? undefined : `DEFAULT ${column.defaultSql}`}>
            {column.primaryKeyPosition > 0 && <KeyRound className="size-3 text-amber-500" aria-label={text.primaryKey} />}
            <span className="break-all">{column.name}</span>
            <span className="text-[10px] opacity-70">{column.declaredType || text.untyped}</span>
            {column.primaryKeyPosition > 0 && <span className="text-[10px]">PK{column.primaryKeyPosition}</span>}
            {column.notNull && <span className="text-[10px]">NOT NULL</span>}
            {column.hidden !== 0 && <span className="text-[10px]">{text.hidden} {column.hidden}</span>}
          </div>
        ))}
        {object.ddl && (
          <>
            <Button size="xs" variant="ghost" aria-expanded={showDefinition}
              onClick={() => setShowDefinition(!showDefinition)}>
              {showDefinition ? text.hideDdl : text.showDdl}
            </Button>
            {showDefinition && (
              <pre className="max-h-56 overflow-auto whitespace-pre-wrap break-words rounded border bg-background p-2 text-foreground">
                {object.ddl}
              </pre>
            )}
          </>
        )}
        {object.kind === "index" && object.ddl === null && (
          <p className="py-1">{text.implicitIndex}</p>
        )}
      </div>
    </details>
    {menu && <div role="group" aria-label={text.objectActions} className="ml-6 flex w-fit gap-1 rounded border bg-popover p-1 shadow-sm"
      onBlur={event => {
        if (!event.currentTarget.contains(event.relatedTarget)) setMenu(false);
      }}
      onKeyDown={event => {
        if (event.key === "Escape") {
          setMenu(false);
          details.current?.querySelector("summary")?.focus();
        }
      }}>
      {browsable && (
        <button type="button" autoFocus className="rounded px-2 py-1 text-xs hover:bg-muted"
          onClick={() => { setMenu(false); onBrowse(); }}>{text.browse}</button>
      )}
      {onDesign && object.ddl && (
        <button type="button" className="rounded px-2 py-1 text-xs hover:bg-muted"
          onClick={() => { setMenu(false); onDesign(); }}>{text.design}</button>
      )}
      {object.ddl && (
        <button type="button" autoFocus={!browsable} className="rounded px-2 py-1 text-xs hover:bg-muted"
          onClick={() => {
            if (details.current) details.current.open = true;
            setShowDefinition(true);
            setMenu(false);
            details.current?.querySelector("summary")?.focus();
          }}>{text.showDdl}</button>
      )}
    </div>}
    </div>
  );
}

interface ExplorerSidebarProps {
  onNewConnection: () => void;
  onOpenRemoteQuery?: (id: string) => void;
  onOpenRemoteTable?: (id: string, object: RemoteSchemaObject) => void;
  onOpenPostgresDesigner?: (id: string, namespace?: string, table?: string) => void;
  onCreateTable?: (id: string) => void;
  onDesignObject?: (id: string, kind: SqliteSchemaObjectKind, name?: string) => void;
  onOpenTools?: (id: string) => void;
  onOpenTable?: (connectionId: string, schema: "main", table: string) => void;
}

export function ExplorerSidebar({ onNewConnection, onOpenTable, onCreateTable, onDesignObject, onOpenTools, onOpenRemoteQuery, onOpenRemoteTable, onOpenPostgresDesigner }: ExplorerSidebarProps) {
  const { explorer: text, objectKinds } = useSqliteText();
  const workspace = useSqliteWorkspace();
  const [browseError, setBrowseError] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [groupDraft, setGroupDraft] = useState<string | null>(null);
  const organization = useConnectionOrganization(workspace.connections);
  const groups = new Map<string, typeof workspace.connections[number][]>();
  for (const connection of workspace.connections) {
    const group = organization(connection.id).group;
    const members = groups.get(group) ?? [];
    members.push(connection);
    groups.set(group, members);
  }
  const selected = workspace.connections.find((connection) => connection.id === workspace.selectedId);
  const schema = selected ? workspace.schemas[selected.id] : undefined;
  const objects = schema?.status === "ready" ? schema.snapshot.objects : [];
  const term = filter.trim().toLocaleLowerCase();

  return (
    <aside aria-label={text.label} className="flex h-full min-h-0 w-full flex-col bg-muted/30">
      <div className="flex h-11 items-center justify-between gap-2 px-3">
        <div className="flex items-center gap-2">
          <FolderTree className="size-4 text-muted-foreground" />
          <span className="text-xs font-semibold tracking-wide">{text.title}</span>
        </div>
        <Button size="icon-xs" variant="ghost" aria-label={text.newDatabase} title={text.newConnection} onClick={onNewConnection}>
          <Plus className="size-4" />
        </Button>
      </div>
      <Separator />
      <div className="min-h-0 flex-1 overflow-y-auto p-3">
        <div className="mb-2 flex items-center gap-2 text-sm font-semibold">
          <Database className="size-4 text-muted-foreground" />
          {text.connections}
        </div>
        {workspace.loading && <p role="status" className="text-xs text-muted-foreground">{text.loadingConnections}</p>}
        {workspace.error && (
          <div role="alert" className="my-2 rounded border border-destructive/40 p-2 text-xs text-destructive">
            {workspace.error}
            <Button size="xs" variant="ghost" onClick={dismissSqliteError}>{text.clear}</Button>
          </div>
        )}
        {!workspace.loading && workspace.connections.length === 0 && (
          <div className="rounded-md border border-dashed p-3 text-xs text-muted-foreground">
            {text.noConnections}
          </div>
        )}
        <div className="space-y-1">
          {[...groups].sort(([left], [right]) => left.localeCompare(right)).map(([group, members]) => (
            <section key={group} aria-label={group || text.ungrouped} className="space-y-1">
              {group && <h3 className="break-words py-1 text-xs font-medium text-muted-foreground">{group}</h3>}
              {members.sort((left, right) => Number(organization(right.id).favorite) - Number(organization(left.id).favorite)).map(connection => (
            <div key={connection.id} className="rounded border border-border/60">
              <div className="flex items-center gap-1 p-1">
                <button
                  type="button"
                  title={connection.path}
                  aria-pressed={workspace.selectedId === connection.id}
                  onClick={() => { selectSqliteConnection(connection.id); setFilter(""); setGroupDraft(null); }}
                  className={`flex min-w-0 flex-1 items-center gap-1 rounded px-1 py-1 text-left text-xs hover:bg-muted ${workspace.selectedId === connection.id ? "bg-muted font-semibold" : ""}`}
                >
                  <Database className="size-3.5 shrink-0" />
                  <span className="truncate">{connection.path.split(/[/\\]/).pop() || connection.path}</span>
                  {connection.readOnly && <span className="shrink-0 text-[10px] text-muted-foreground">RO</span>}
                </button>
                <Button size="icon-xs" variant="ghost" aria-label={organization(connection.id).favorite ? text.removeFavorite : text.addFavorite}
                  aria-pressed={organization(connection.id).favorite}
                  onClick={() => void organizeConnection(connection.path, { favorite: !organization(connection.id).favorite })
                    .catch(error => setBrowseError(error instanceof Error ? error.message : text.favoriteError))}>
                  <Star className={`size-3.5 ${organization(connection.id).favorite ? "fill-amber-400 text-amber-500" : ""}`} />
                </Button>
                <Button
                  size="icon-xs" variant="ghost" title={text.refreshSchema} aria-label={`${text.refreshSchema} · ${connection.path}`}
                  disabled={workspace.closingIds.includes(connection.id)}
                  onClick={() => void refreshSqliteSchema(connection.id)}
                ><RefreshCw className="size-3.5" /></Button>
                <Button size="icon-xs" variant="ghost"
                  title={connection.readOnly ? text.openReadWrite : text.openReadOnly}
                  aria-label={connection.readOnly ? text.openReadWrite : text.openReadOnly}
                  disabled={workspace.closingIds.includes(connection.id)}
                  onClick={() => void switchSqliteConnectionMode(connection.id).catch(() => undefined)}
                >{connection.readOnly ? <LockKeyholeOpen className="size-3.5" /> : <LockKeyhole className="size-3.5" />}</Button>
                <Button
                  size="icon-xs" variant="ghost" title={text.closeConnection} aria-label={`${text.closeConnection} · ${connection.path}`}
                  disabled={workspace.closingIds.includes(connection.id)}
                  onClick={() => void removeSqliteConnection(connection.id).catch(() => undefined)}
                ><Trash2 className="size-3.5" /></Button>
              </div>
            </div>
              ))}
            </section>
          ))}
        </div>
        {onOpenRemoteQuery && onOpenRemoteTable &&
          <RemoteExplorer openQuery={onOpenRemoteQuery} openTable={onOpenRemoteTable} openPostgresDesigner={onOpenPostgresDesigner} />}
        {selected && (
          <div className="mt-3" key={selected.id}>
            {groupDraft === null ? (
              <Button size="xs" variant="ghost" className="mb-2" onClick={() => setGroupDraft(organization(selected.id).group)}>{text.connectionGroup}</Button>
            ) : <form className="mb-2 flex flex-wrap items-center gap-1" onSubmit={event => {
              event.preventDefault();
              void organizeConnection(selected.path, { group: groupDraft }).then(() => setGroupDraft(null))
                .catch(error => setBrowseError(error instanceof Error ? error.message : text.groupError));
            }}>
              <input value={groupDraft} maxLength={40} aria-label={text.groupLabel} placeholder={text.groupPlaceholder} autoFocus
                className="min-w-20 flex-1 rounded border bg-background px-2 py-1 text-xs"
                onChange={event => setGroupDraft(event.target.value)} />
              <Button type="submit" size="xs" variant="outline">{text.save}</Button>
              <Button type="button" size="xs" variant="ghost" onClick={() => setGroupDraft(null)}>{text.cancel}</Button>
            </form>}
            {onCreateTable && !selected.readOnly && (
              <Button size="xs" variant="outline" className="mb-2"
                onClick={() => onCreateTable(selected.id)}>{text.newTable}</Button>
            )}
            {onOpenTools && (
              <Button size="xs" variant="outline" className="mb-2 ml-1"
                onClick={() => onOpenTools(selected.id)}>{text.tools}</Button>
            )}
            <input
              className="mb-2 w-full rounded border bg-background px-2 py-1 text-xs"
              type="search"
              aria-label={text.filter}
              placeholder={text.filterPlaceholder}
              value={filter}
              onChange={(event) => setFilter(event.target.value)}
            />
            {browseError && <p role="alert" className="py-1 text-xs text-destructive">{browseError}</p>}
            {schema?.status === "loading" && (
              <p role="status" className="flex items-center gap-2 text-xs text-muted-foreground">
                <LoaderCircle className="size-3.5 animate-spin" /> {text.loadingSchema}
              </p>
            )}
            {schema?.status === "error" && (
              <div role="alert" className="rounded border border-destructive/40 p-2 text-xs text-destructive">
                {schema.message}
                <Button size="xs" variant="ghost" onClick={() => void refreshSqliteSchema(selected.id)}>{text.retry}</Button>
              </div>
            )}
            {schema?.status === "ready" && GROUPS.map((kind) => {
              const matching = objects.filter((object) => object.kind === kind && (
                !term || object.name.toLocaleLowerCase().includes(term) ||
                object.tableName.toLocaleLowerCase().includes(term) ||
                object.columns.some((column) => column.name.toLocaleLowerCase().includes(term))
              ));
              return (
                <details key={kind} className="group/category" open>
                  <summary className="flex cursor-pointer items-center gap-1 rounded px-1 py-1.5 text-xs font-semibold hover:bg-muted">
                    <ChevronRight className="size-3.5 transition-transform group-open/category:rotate-90" />
                    {objectKinds[kind]} ({matching.length})
                  </summary>
                  {kind !== "table" && !selected.readOnly && onDesignObject && (
                    <Button size="xs" variant="ghost" onClick={() => onDesignObject(selected.id, kind)}>{text.createObject}</Button>
                  )}
                  {matching.map((object) => <SchemaObjectNode key={`${object.kind}:${object.name}`} object={object} text={text}
                    onDesign={onDesignObject && !object.name.toLowerCase().startsWith("sqlite_") ?
                      () => onDesignObject(selected.id, object.kind, object.name) : undefined}
                    onBrowse={() => {
                    setBrowseError(null);
                    try { onOpenTable?.(selected.id, schema.snapshot.schema, object.name); }
                    catch (error) { setBrowseError(error instanceof Error ? error.message : text.browseError); }
                  }} />)}
                  {matching.length === 0 && <p className="pl-5 text-xs text-muted-foreground">{text.noMatch}</p>}
                </details>
              );
            })}
          </div>
        )}
      </div>
    </aside>
  );
}
