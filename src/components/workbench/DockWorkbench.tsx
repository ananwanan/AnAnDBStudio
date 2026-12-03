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
import { CreateTablePanel } from "@/components/schema-designer/CreateTablePanel";
import { DataResultPanel } from "@/components/data-browser/DataResultPanel";
import { ErDiagramPanel } from "@/components/er-diagram/ErDiagramPanel";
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
    "schema-compare": SchemaComparePanel,
    "er-diagram": ({ containerApi }: IDockviewPanelProps) => <ErDiagramPanel
      openDesigner={(connectionId, name) => openSqliteSchemaDesigner(containerApi, connectionId, { kind: "table", name })} />,
    "create-table": CreateTablePanel,
    "schema-designer": SchemaDesignerPanel,
  }), [onNewConnection]);
  const [api, setApi] = useState<DockApi | null>(null);

  function handleReady(event: DockviewReadyEvent) {
    const instance = event.api;
    restoreLayout(instance);
    reconcileSqlTabs(instance);
    removeRestoredDataTabs(instance);
    for (const panel of [...instance.panels]) {
      if (panel.id.startsWith("schema-create-") || panel.id.startsWith("schema-design-")) instance.removePanel(panel);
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
