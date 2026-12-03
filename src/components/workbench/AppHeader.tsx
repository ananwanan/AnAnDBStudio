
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

const menus = ["文件", "编辑", "视图", "工具"];

interface AppHeaderProps {
    onNewConnection: () => void;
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
    onNewQuery,
    onRestoreQuery,
    canRestoreQuery,
    onResetLayout,
    canResetLayout,
    onOpenPanel,
    onCloseActivePanel,
    activePanel,
}: AppHeaderProps) {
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
                    <AboutButton />
                    <ThemeSwitcher />
                </div>
            </div>

            <div className="flex h-9 items-center gap-5 border-t px-4">
                {menus.map((menu) => (
                    <span
                        key={menu}
                        className="text-xs text-muted-foreground"
                    >
                        {menu}
                    </span>
                ))}
            </div>

            <div className="flex h-11 min-w-0 items-center gap-2 overflow-x-auto whitespace-nowrap border-t px-3">
                <Button className="shrink-0" size="sm" variant="outline" onClick={onNewConnection}>
                    <Plus className="size-4" />
                    新建连接
                </Button>

                <Button
                    className="shrink-0"
                    size="sm"
                    variant={activePanel === "query" ? "default" : "outline"}
                    disabled={!canResetLayout}
                    onClick={onNewQuery}
                    title="创建新的 SQL 编辑标签（Ctrl+N）"
                >
                    <FileCode2 className="size-4" />
                    新建查询
                </Button>
                <Button
                    className="shrink-0"
                    size="sm"
                    variant="ghost"
                    disabled={!canRestoreQuery}
                    onClick={onRestoreQuery}
                    title="恢复最近关闭的 SQL 查询草稿"
                >
                    恢复查询
                </Button>
                <Button
                    className="shrink-0"
                    size="sm"
                    variant="ghost"
                    disabled={!canResetLayout}
                    onClick={onResetLayout}
                    title="恢复默认工作台布局"
                >
                    <RotateCcw className="size-4" />
                    重置布局
                </Button>

                <div className="flex items-center gap-1 border-l pl-2">
                    <Button
                        size="sm"
                        className="shrink-0"
                        variant={activePanel === "explorer" ? "default" : "ghost"}
                        aria-pressed={activePanel === "explorer"}
                        disabled={!canResetLayout}
                        onClick={() => onOpenPanel("explorer")}
                        title="打开或激活 Explorer"
                    >
                        <PanelLeft className="size-4" />
                        Explorer
                    </Button>

                    <Button
                        size="sm"
                        variant={activePanel === "welcome" ? "default" : "ghost"}
                        aria-pressed={activePanel === "welcome"}
                        disabled={!canResetLayout}
                        onClick={() => onOpenPanel("welcome")}
                        title="打开或激活 Welcome"
                    >
                        <House className="size-4" />
                        Welcome
                    </Button>

                    <Button
                        size="sm"
                        variant={activePanel === "results" ? "default" : "ghost"}
                        aria-pressed={activePanel === "results"}
                        disabled={!canResetLayout}
                        onClick={() => onOpenPanel("results")}
                        title="打开或激活 Results"
                    >
                        <Table2 className="size-4" />
                        Results
                    </Button>

                    <Button
                        size="sm"
                        variant="outline"
                        disabled={activePanel === null}
                        onClick={onCloseActivePanel}
                        title="关闭当前活动面板"
                    >
                        <X className="size-4" />
                        关闭面板
                    </Button>
                </div>

                <span className="ml-auto hidden text-xs text-muted-foreground sm:block">
                    Database Workbench
                </span>
            </div>
        </header>
    );
}
