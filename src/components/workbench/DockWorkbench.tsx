import { useEffect, useMemo, useState } from "react";
import {
  DockviewReact,
  DockviewDefaultTab,
  themeDark,
  themeLight,
  type DockviewReadyEvent,
  type IDockviewPanelProps,
  type IDockviewPanelHeaderProps,
} from "dockview-react";
import {
  restoreLayout,
  subscribeLayoutPersistence,
  type DockApi,
} from "@/lib/dock-layout";
import { closeDataTab, openDataTab, removeRestoredDataTabs } from "@/lib/data-tabs";
import { openSqliteSchemaDesigner, SchemaDesignerPanel } from "@/components/schema-designer/SchemaDesignerPanel";
import { SqliteToolsPanel } from "@/components/sqlite-tools/SqliteToolsPanel";
import { openSqliteTools } from "@/components/sqlite-tools/open-tools";
import { CreateTablePanel } from "@/components/schema-designer/CreateTablePanel";
import { PostgresDesigner } from "@/components/postgres/PostgresDesigner";
import { RemoteQueryPanel } from "@/components/remote-database/RemoteQueryPanel";
import { MySqlDesigner } from "@/components/mysql/MySqlDesigner";
import { RemoteTablePanel } from "@/components/remote-database/RemoteTablePanel";
import { DataResultPanel } from "@/components/data-browser/DataResultPanel";
import { ErDiagramPanel } from "@/components/er-diagram/ErDiagramPanel";
import { getRemoteSchema, type RemoteSchemaObject } from "@/services/remote-database";
import type { RemoteSchemaSource } from "@/services/schema-sources";
import { notifyRemoteSchemaChanged, useRemoteConnections } from "@/stores/remote-workspace";
import { SchemaComparePanel } from "@/components/schema-compare/SchemaComparePanel";
import { reconcileSqlTabs } from "@/lib/sql-tabs";
import { useTheme } from "@/components/theme-provider";
import { ActivityPanel } from "./ActivityPanel";
import { ExplorerSidebar } from "./ExplorerSidebar";
import { WelcomePanel } from "./WelcomePanel";
import { ResultsPanel } from "./ResultsPanel";
import { SqlEditorPanel } from "./SqlEditorPanel";

interface DockWorkbenchProps {
  onNewConnection: () => void;
  onApiReady: (api: DockApi) => void;
}

function DataTab(props: IDockviewPanelHeaderProps) {
  return <DockviewDefaultTab {...props} closeActionOverride={() => closeDataTab(props.containerApi, props.api.id)} />;
}

const tabs = { "data-tab": DataTab };

function useRemoteSchemaSources() {
  const connections = useRemoteConnections();
  return useMemo(() => connections.filter(connection => connection.connected).map<RemoteSchemaSource>(connection => ({
    id: connection.id,
    label: `${connection.info.database} · ${connection.config.host} · ${connection.info.dialect}`,
    dialect: connection.info.dialect,
    scope: JSON.stringify([connection.info.dialect, connection.config.host, connection.config.port,
      connection.info.database, connection.config.username]),
    load: () => getRemoteSchema(connection.id),
  })), [connections]);
}

function openRemoteTablePanel(api: DockApi, connectionId: string, object: RemoteSchemaObject) {
  const existing = api.panels.find(panel => panel.id.startsWith("remote-table-") &&
    panel.params?.connectionId === connectionId && panel.params.namespace === object.namespace &&
    panel.params.table === object.name);
  if (existing) {
    existing.api.setActive();
    return;
  }
  api.addPanel({
    id: `remote-table-${crypto.randomUUID()}`, component: "remote-table", tabComponent: "data-tab", title: object.name,
    params: { connectionId, namespace: object.namespace, table: object.name, object },
    position: { referencePanel: api.getPanel("explorer")?.id ?? api.activePanel?.id, direction: "right" },
  });
}

function openPostgresDesignerPanel(api: DockApi, connectionId: string, namespace: string, table?: string) {
  const existing = api.panels.find(panel => panel.id.startsWith("postgres-designer-") &&
    panel.params?.connectionId === connectionId && panel.params.namespace === namespace && panel.params.table === table);
  if (existing) {
    existing.api.setActive();
    return;
  }
  const reference = api.getPanel("explorer") ?? api.activePanel;
  api.addPanel({
    id: `postgres-designer-${crypto.randomUUID()}`, component: "postgres-designer", title: table ?? "PostgreSQL 结构设计",
    params: { connectionId, namespace, table }, renderer: "always", tabComponent: "data-tab",
    ...(reference ? { position: { referencePanel: reference.id, direction: "right" } } : {}),
  });
}

function LiveErDiagram({ containerApi }: IDockviewPanelProps) {
  const sources = useRemoteSchemaSources();
  const connections = useRemoteConnections();
  const [mysql, setMySql] = useState<{ connectionId: string; object: RemoteSchemaObject }>();
  return <>
    <ErDiagramPanel remoteSources={sources}
      openDesigner={(connectionId, name) => openSqliteSchemaDesigner(containerApi, connectionId, { kind: "table", name })}
      openRemoteDesigner={(connectionId, object) => {
        const connection = connections.find(item => item.id === connectionId);
        if (!connection?.info.capabilities.schemaDesigner) openRemoteTablePanel(containerApi, connectionId, object);
        else if (connection.info.dialect === "postgresql") openPostgresDesignerPanel(containerApi, connectionId, object.namespace, object.name);
        else setMySql({ connectionId, object });
      }} />
    {mysql && <MySqlDesigner connection={mysql.connectionId}
      target={{ kind: "object", namespace: mysql.object.namespace, object: mysql.object }}
      onApplied={() => notifyRemoteSchemaChanged(mysql.connectionId)} onClose={() => setMySql(undefined)} />}
  </>;
}

function LiveSchemaCompare() {
  return <SchemaComparePanel remoteSources={useRemoteSchemaSources()} />;
}


function useDockTheme() {
  const { theme } = useTheme();
  const [systemDark, setSystemDark] = useState(() =>
    window.matchMedia("(prefers-color-scheme: dark)").matches,
  );
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const update = (event: MediaQueryListEvent) => setSystemDark(event.matches);
    setSystemDark(media.matches);
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  return theme === "dark" || (theme === "system" && systemDark) ? themeDark : themeLight;
}

export function DockWorkbench({ onApiReady, onNewConnection }: DockWorkbenchProps) {
  const theme = useDockTheme();
  const components = useMemo(() => ({
    explorer: ({ containerApi }: IDockviewPanelProps) => <ExplorerSidebar onNewConnection={onNewConnection}
      onDesignObject={(connectionId, kind, name) => {
        if (name !== undefined) openSqliteSchemaDesigner(containerApi, connectionId, { kind, name });
        else if (kind !== "table") openSqliteSchemaDesigner(containerApi, connectionId, { kind });
      }}
      onOpenTools={connectionId => openSqliteTools(containerApi, connectionId)}
      onOpenPostgresDesigner={(connectionId, namespace, table) => openPostgresDesignerPanel(containerApi, connectionId, namespace, table)}
      onOpenRemoteQuery={connectionId => containerApi.addPanel({
        id: `remote-query-${crypto.randomUUID()}`, component: "remote-query", title: "远程 SQL",
        params: { connectionId }, renderer: "always",
        position: { referencePanel: "explorer", direction: "right" },
      })}
      onOpenRemoteTable={(connectionId, object) => openRemoteTablePanel(containerApi, connectionId, object)}
      onCreateTable={connectionId => {
        const id = `schema-create-${connectionId}`;
        const existing = containerApi.getPanel(id);
        if (existing) existing.api.setActive();
        else containerApi.addPanel({
          id, component: "create-table", tabComponent: "data-tab", title: "新建表",
          params: { connectionId }, renderer: "always",
          position: { referencePanel: "explorer", direction: "right" },
        });
      }}
      onOpenTable={(connectionId, schema, table) => openDataTab(containerApi, { kind: "table", connectionId, schema, table }, table)} />,
    welcome: () => <WelcomePanel />,
    activity: ActivityPanel,
    results: ResultsPanel,
    "sql-editor": SqlEditorPanel,
    "data-result": DataResultPanel,
    "sqlite-tools": SqliteToolsPanel,
    "schema-compare": LiveSchemaCompare,
    "er-diagram": LiveErDiagram,
    "create-table": CreateTablePanel,
    "schema-designer": SchemaDesignerPanel,
    "remote-query": RemoteQueryPanel,
    "remote-table": RemoteTablePanel,
    "postgres-designer": PostgresDesigner,
  }), [onNewConnection]);
  const [api, setApi] = useState<DockApi | null>(null);

  function handleReady(event: DockviewReadyEvent) {
    const instance = event.api;
    restoreLayout(instance);
    reconcileSqlTabs(instance);
    removeRestoredDataTabs(instance);
    for (const panel of instance.panels.slice()) {
      if (/^(schema-create-|schema-design-|sqlite-tools-|remote-query-|remote-table-|postgres-designer-)/.test(panel.id)) instance.removePanel(panel);
    }
    setApi(instance);
    onApiReady(instance);
  }

  useEffect(() => {
    if (!api) return;
    return subscribeLayoutPersistence(api);
  }, [api]);

  return (
    <section aria-label="数据库工作区" className="min-h-0 min-w-0 flex-1">
      <div className="h-full w-full min-h-0 min-w-0">
        <DockviewReact
          className="anandb-dockview"
          theme={theme}
          dndStrategy="pointer"
          components={components}
          tabComponents={tabs}
          onReady={handleReady}
        />
      </div>
    </section>
  );
}
