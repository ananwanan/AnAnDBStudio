
import { FileCode2, Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { AboutButton } from "@/components/app-info/AboutButton";
import { ThemeSwitcher } from "@/components/theme-switcher";
import { RotateCcw } from "lucide-react";
import {
    PanelLeft,
    House,
    Table2,
    X,
} from "lucide-react";

import type { ActivePanelKind, WorkbenchPanelId } from "@/lib/workbench-panels";

import { useWorkbenchText } from "@/i18n/workbench";

interface AppHeaderProps {
    onNewConnection: () => void;
    onOpenPalette: () => void;
    onNewQuery: () => void;
    onRestoreQuery: () => void;
    canRestoreQuery: boolean;
    onResetLayout: () => void;
    canResetLayout: boolean;
    onOpenPanel: (id: WorkbenchPanelId) => void;
    onCloseActivePanel: () => void;
    activePanel: ActivePanelKind;
}

export function AppHeader({
    onNewConnection,
    onOpenPalette,
    onNewQuery,
    onRestoreQuery,
    canRestoreQuery,
    onResetLayout,
    canResetLayout,
    onOpenPanel,
    onCloseActivePanel,
    activePanel,
}: AppHeaderProps) {
    const text = useWorkbenchText();
    return (
        <header className="shrink-0 border-b bg-card">
            <div className="flex h-12 items-center justify-between gap-3 px-4">
                <div className="flex min-w-0 items-center gap-2">
                    <img src="/anandb-icon.png" alt="" className="size-6 shrink-0" />
                    <span className="truncate text-sm font-semibold">
                        AnAnDB Studio
                    </span>
                </div>

                <div className="flex items-center gap-2">
                    <Button size="sm" variant="outline" disabled={!canResetLayout} onClick={onOpenPalette}>
                        {text.openPalette}
                    </Button>
                    <AboutButton />
                    <ThemeSwitcher />
                </div>
            </div>

            <div className="flex h-11 min-w-0 items-center gap-2 overflow-x-auto whitespace-nowrap border-t px-3">
                <Button className="shrink-0" size="sm" variant="outline" onClick={onNewConnection}>
                    <Plus className="size-4" />
                    {text.newConnection}
                </Button>

                <Button
                    className="shrink-0"
                    size="sm"
                    variant={activePanel === "query" ? "default" : "outline"}
                    disabled={!canResetLayout}
                    onClick={onNewQuery}
                    title={text.query}
                >
                    <FileCode2 className="size-4" />
                    {text.query}
                </Button>
                <Button
                    className="shrink-0"
                    size="sm"
                    variant="ghost"
                    disabled={!canRestoreQuery}
                    onClick={onRestoreQuery}
                    title={text.restore}
                >
                    {text.restore}
                </Button>
                <Button
                    className="shrink-0"
                    size="sm"
                    variant="ghost"
                    disabled={!canResetLayout}
                    onClick={onResetLayout}
                    title={text.reset}
                >
                    <RotateCcw className="size-4" />
                    {text.reset}
                </Button>

                <div className="flex items-center gap-1 border-l pl-2">
                    <Button
                        size="sm"
                        className="shrink-0"
                        variant={activePanel === "explorer" ? "default" : "ghost"}
                        aria-pressed={activePanel === "explorer"}
                        disabled={!canResetLayout}
                        onClick={() => onOpenPanel("explorer")}
                        title={text.explorer}
                    >
                        <PanelLeft className="size-4" />
                        {text.explorer}
                    </Button>

                    <Button
                        size="sm"
                        variant={activePanel === "welcome" ? "default" : "ghost"}
                        aria-pressed={activePanel === "welcome"}
                        disabled={!canResetLayout}
                        onClick={() => onOpenPanel("welcome")}
                        title={text.welcome}
                    >
                        <House className="size-4" />
                        {text.welcome}
                    </Button>

                    <Button
                        size="sm"
                        variant={activePanel === "results" ? "default" : "ghost"}
                        aria-pressed={activePanel === "results"}
                        disabled={!canResetLayout}
                        onClick={() => onOpenPanel("results")}
                        title={text.results}
                    >
                        <Table2 className="size-4" />
                        {text.results}
                    </Button>

                    <Button size="sm" variant={activePanel === "er-diagram" ? "default" : "ghost"}
                        className="shrink-0" disabled={!canResetLayout}
                        onClick={() => onOpenPanel("er-diagram")}>{text.erDiagram}</Button>
                    <Button size="sm" variant={activePanel === "schema-compare" ? "default" : "ghost"}
                        className="shrink-0" disabled={!canResetLayout}
                        onClick={() => onOpenPanel("schema-compare")}>{text.schemaCompare}</Button>
                    <Button
                        size="sm"
                        variant="outline"
                        disabled={activePanel === null}
                        onClick={onCloseActivePanel}
                        title={text.closePanel}
                    >
                        <X className="size-4" />
                        {text.closePanel}
                    </Button>
                </div>

                <span className="ml-auto hidden text-xs text-muted-foreground sm:block">
                    {text.application}
                </span>
            </div>
        </header>
    );
}
