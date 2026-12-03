import { useWorkbenchPreferences } from "@/stores/workbench-preferences";

const english = {
  application: "Database Workbench",
  newConnection: "New connection",
  query: "New query",
  restore: "Restore query",
  reset: "Reset layout",
  explorer: "Explorer",
  welcome: "Welcome",
  results: "Results",
  erDiagram: "ER Diagram",
  schemaCompare: "Schema Compare",
  activity: "Activity",
  openPalette: "Commands",
  palette: "Command palette",
  search: "Search commands and database objects",
  noMatch: "No matching commands or objects.",
  close: "Close",
  closePanel: "Close panel",
  settings: "Preferences",
  language: "Language",
  shortcut: "Command shortcut",
  disabled: "Disabled",
  settingsWriteFailed: "Preferences are active for this session. Local storage is unavailable.",
} as const;

const chinese: Record<keyof typeof english, string> = {
  application: "数据库工作台",
  newConnection: "新建连接",
  query: "新建查询",
  restore: "恢复查询",
  reset: "重置布局",
  explorer: "资源管理器",
  welcome: "欢迎页",
  results: "结果",
  erDiagram: "实体关系图",
  schemaCompare: "结构比较",
  activity: "活动",
  openPalette: "命令",
  palette: "命令面板",
  search: "搜索命令和数据库对象",
  noMatch: "没有匹配的命令或对象。",
  close: "关闭",
  closePanel: "关闭面板",
  settings: "偏好设置",
  language: "语言",
  shortcut: "命令面板快捷键",
  disabled: "禁用",
  settingsWriteFailed: "偏好设置已在本次会话生效，本地存储不可用。",
};

export function useWorkbenchText() {
  return useWorkbenchPreferences().language === "en" ? english : chinese;
}
