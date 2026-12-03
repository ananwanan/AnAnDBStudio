import { useEffect, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import type { RemoteSchemaObject } from "@/services/remote-database";
import type { RemoteSchemaSource } from "@/services/schema-sources";
import { saveWorkbenchFile } from "@/services/workbench-files";
import { refreshSqliteSchema, useSqliteWorkspace } from "@/stores/sqlite-workspace";
import { LogicalRelationshipForm } from "./LogicalRelationshipForm";
import { DiagramCanvas } from "./DiagramCanvas";
import { restoreDiagramLayout, saveDiagramLayout } from "./diagram-layout";
import { pngDiagram, svgDiagram } from "./export-diagram";
import {
  arrangeEntities, graphBounds, NODE_WIDTH, nodeHeight, remoteGraph, sqliteGraph,
  type Bounds, type Entity, type EntityGraph, type Positions, type Relationship,
} from "./graph";

const fieldClass = "max-w-52 rounded border border-input bg-background px-2 py-1 text-xs";

interface DiagramProps {
  graph: EntityGraph;
  scope: string;
  openDesigner?: (entity: Entity) => void;
}

export function ErDiagram({ graph, scope, openDesigner }: DiagramProps) {
  const automatic = useMemo(() => arrangeEntities(graph), [graph]);
  const namespaces = useMemo(() => [...new Set(graph.entities.map(entity => entity.namespace))], [graph]);
  const [logical, setLogical] = useState<Relationship[]>([]);
  const [layout, setLayout] = useState<Positions>({});
  const [view, setView] = useState<Bounds | null>(null);
  const [namespace, setNamespace] = useState("");
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState(false);
  const [working, setWorking] = useState(false);
  const visibleGraph = useMemo(() => {
    const entities = namespace ? graph.entities.filter(entity => entity.namespace === namespace) : graph.entities;
    const ids = new Set(entities.map(entity => entity.id));
    return {
      entities,
      relationships: [...graph.relationships, ...logical].filter(item => ids.has(item.source) && ids.has(item.target)),
    };
  }, [graph, logical, namespace]);
  const positions = useMemo(() => ({ ...automatic, ...layout }), [automatic, layout]);
  const bounds = useMemo(() => graphBounds(visibleGraph.entities, positions), [visibleGraph, positions]);
  const matches = visibleGraph.entities.filter(entity =>
    `${entity.namespace}.${entity.name}`.toLowerCase().includes(search.trim().toLowerCase()));
  const actualView = view ?? bounds;

  function focusEntity(id: string) {
    const entity = visibleGraph.entities.find(item => item.id === id);
    const point = positions[id];
    if (!entity || !point) return;
    const width = Math.min(actualView.width, 1300);
    const height = Math.min(actualView.height, 820);
    setSelected(id);
    setView({
      width, height,
      x: point.x + (NODE_WIDTH - width) / 2,
      y: point.y + (Math.min(nodeHeight(entity), height - 20) - height) / 2,
    });
  }

  async function displayResult(operation: () => Promise<string | undefined>) {
    setNotice(null);
    setError(false);
    setWorking(true);
    try {
      setNotice((await operation()) ?? null);
    } catch (failure) {
      setError(true);
      setNotice(failure instanceof Error ? failure.message : "无法处理图表。");
    } finally {
      setWorking(false);
    }
  }

  return <>
    <div className="shrink-0 space-y-1 border-b bg-card px-3 py-2">
      <div className="flex flex-wrap items-center gap-2">
        {namespaces.length > 1 && <label className="flex items-center gap-1 text-xs">
          Schema
          <select className={fieldClass} value={namespace} onChange={event => {
            setNamespace(event.target.value);
            setSelected(null);
            setView(null);
          }}>
            <option value="">全部</option>
            {namespaces.map(name => <option key={name}>{name}</option>)}
          </select>
        </label>}
        <input type="search" value={search} className={fieldClass} aria-label="查找实体" placeholder="查找表名"
          onChange={event => setSearch(event.target.value)} />
        {search.trim() && <select aria-label="定位匹配的表" value="" className={fieldClass}
          onChange={event => focusEntity(event.target.value)}>
          <option value="">{matches.length ? `定位表（${matches.length}）` : "无匹配表"}</option>
          {matches.map(entity => <option value={entity.id} key={entity.id}>{entity.namespace}.{entity.name}</option>)}
        </select>}
        <Button size="sm" variant="outline" onClick={() => { setLayout({}); setView(null); }}>自动布局</Button>
        <Button size="sm" variant="outline" disabled={working || !graph.entities.length} onClick={() => void displayResult(async () => {
          await saveDiagramLayout(scope, graph.entities, positions);
          return "已保存布局。";
        })}>保存布局</Button>
        <Button size="sm" variant="outline" disabled={working || !graph.entities.length} onClick={() => void displayResult(async () => {
          const saved = await restoreDiagramLayout(scope, graph.entities);
          if (!Object.keys(saved).length) return "没有可恢复的布局。";
          setLayout(saved);
          setView(null);
          return "已恢复布局。";
        })}>恢复布局</Button>
        {(["svg", "png"] as const).map(format => <Button key={format} size="sm" variant="outline"
          disabled={working || !visibleGraph.entities.length} onClick={() => void displayResult(async () => {
            const data = format === "svg" ? svgDiagram(visibleGraph, positions) : pngDiagram(visibleGraph, positions);
            return await saveWorkbenchFile(format, data) ? "已导出图表。" : undefined;
          })}>导出 {format.toUpperCase()}</Button>)}
      </div>
      {graph.entities.length > 0 && <LogicalRelationshipForm entities={graph.entities} relationships={logical}
        add={relationship => setLogical(items => [...items, relationship])}
        remove={id => setLogical(items => items.filter(relationship => relationship.id !== id))} />}
      {notice && <p role={error ? "alert" : "status"} className={`text-xs ${error ? "text-destructive" : "text-muted-foreground"}`}>{notice}</p>}
    </div>
    {visibleGraph.entities.length > 0
      ? <DiagramCanvas graph={visibleGraph} positions={positions} bounds={bounds} view={actualView} setView={setView}
          selectedId={selected} select={setSelected} openDesigner={openDesigner}
          setPosition={(id, point) => setLayout(previous => ({ ...previous, [id]: point }))} />
      : <p className="p-4 text-sm text-muted-foreground">当前结构中没有可绘制的表。</p>}
    <footer className="shrink-0 border-t bg-card px-3 py-1 text-xs text-muted-foreground">
      {visibleGraph.entities.length} 张表 · {visibleGraph.relationships.filter(item => !item.logical).length} 条数据库外键
      {visibleGraph.relationships.some(item => item.logical) && ` · ${visibleGraph.relationships.filter(item => item.logical).length} 条逻辑关系（虚线）`}
    </footer>
  </>;
}

const EMPTY_REMOTE: readonly RemoteSchemaSource[] = [];

export function ErDiagramPanel({
  openDesigner, openRemoteDesigner, remoteSources = EMPTY_REMOTE,
}: {
  openDesigner?: (connectionId: string, name: string) => void;
  openRemoteDesigner?: (connectionId: string, object: RemoteSchemaObject) => void;
  remoteSources?: readonly RemoteSchemaSource[];
}) {
  const { connections, schemas, selectedId } = useSqliteWorkspace();
  const [chosenId, setChosenId] = useState("");
  const [reload, setReload] = useState(0);
  const [remote, setRemote] = useState<{ id: string; graph?: EntityGraph; tables?: readonly RemoteSchemaObject[]; error?: string }>();
  const requestedId = chosenId || selectedId || remoteSources[0]?.id;
  const connection = connections.find(item => item.id === requestedId);
  const remoteSource = remoteSources.find(item => item.id === requestedId);
  const schema = connection ? schemas[connection.id] : undefined;
  const graph = useMemo(() => schema?.status === "ready" ? sqliteGraph(schema.snapshot) : null, [schema]);
  const currentRemote = remote?.id === remoteSource?.id ? remote : undefined;

  useEffect(() => {
    if (!remoteSource) return;
    let closed = false;
    void remoteSource.load().then(snapshot => {
      if (!closed) setRemote({
        id: remoteSource.id, graph: remoteGraph(snapshot), tables: snapshot.objects.filter(object => object.kind === "table"),
      });
    }).catch(failure => {
      if (!closed) setRemote({
        id: remoteSource.id, error: failure instanceof Error ? failure.message : "无法读取远程数据库结构。",
      });
    });
    return () => { closed = true; };
  }, [remoteSource, reload]);

  return <section className="flex h-full min-h-0 flex-col bg-background" aria-label="实体关系图">
    <div className="flex shrink-0 items-center gap-2 border-b bg-card px-3 py-2">
      <label className="flex items-center gap-1 text-xs">
        数据库
        <select className={fieldClass} value={connection?.id ?? remoteSource?.id ?? ""} onChange={event => {
          setChosenId(event.target.value);
          const local = connections.find(item => item.id === event.target.value);
          if (local && !schemas[local.id]) void refreshSqliteSchema(local.id);
        }}>
          <option value="">选择连接</option>
          {connections.map(item => <option value={item.id} key={item.id} title={item.path}>
            {item.path.split(/[/\\]/).pop() || item.path} · SQLite
          </option>)}
          {remoteSources.map(item => <option value={item.id} key={item.id}>{item.label}</option>)}
        </select>
      </label>
      <Button size="sm" variant="ghost" disabled={(!connection && !remoteSource) || schema?.status === "loading"}
        onClick={() => {
          if (connection) void refreshSqliteSchema(connection.id);
          if (remoteSource) { setRemote(undefined); setReload(value => value + 1); }
        }}>刷新结构</Button>
    </div>
    {!connection && !remoteSource && <p className="p-4 text-sm text-muted-foreground">请先打开并选择数据库连接。</p>}
    {connection && !schema && <p className="p-4 text-sm text-muted-foreground">刷新结构后绘制数据库外键。</p>}
    {(schema?.status === "loading" || (remoteSource && !currentRemote)) && <p className="p-4 text-sm" role="status">正在读取结构…</p>}
    {schema?.status === "error" && <p className="p-4 text-sm text-destructive" role="alert">{schema.message}</p>}
    {currentRemote?.error && <p className="p-4 text-sm text-destructive" role="alert">{currentRemote.error}</p>}
    {connection && graph && <ErDiagram key={connection.id} graph={graph} scope={connection.path}
      openDesigner={openDesigner ? entity => openDesigner(connection.id, entity.name) : undefined} />}
    {remoteSource && currentRemote?.graph && <ErDiagram key={remoteSource.id} graph={currentRemote.graph} scope={remoteSource.scope}
      openDesigner={openRemoteDesigner ? entity => {
        const table = currentRemote.tables?.find(object => object.namespace === entity.namespace && object.name === entity.name);
        if (table) openRemoteDesigner(remoteSource.id, table);
      } : undefined} />}
  </section>;
}
