import type { Entity, Positions } from "./graph";

const STORAGE_KEY = "anandb.er.layout.v1";
const MAX_LAYOUTS = 8;
const MAX_SERIALIZED_LAYOUT = 2 * 1024 * 1024;

async function digest(value: string) {
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(value));
  return Array.from(new Uint8Array(bytes), byte => byte.toString(16).padStart(2, "0")).join("");
}

function readLayouts(): Record<string, unknown> {
  const raw = localStorage.getItem(STORAGE_KEY);
  if (!raw || raw.length > MAX_SERIALIZED_LAYOUT) return {};
  const value: unknown = JSON.parse(raw);
  return value && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : {};
}

export async function saveDiagramLayout(scope: string, entities: readonly Entity[], positions: Positions) {
  const key = await digest(scope);
  const entries = await Promise.all(entities.map(async entity => [await digest(entity.id), positions[entity.id]]));
  const layouts = readLayouts();
  delete layouts[key];
  layouts[key] = Object.fromEntries(entries);
  const raw = JSON.stringify(Object.fromEntries(Object.entries(layouts).slice(-MAX_LAYOUTS)));
  if (raw.length > MAX_SERIALIZED_LAYOUT) throw new Error("图表布局超出本地保存上限。");
  localStorage.setItem(STORAGE_KEY, raw);
}

export async function restoreDiagramLayout(scope: string, entities: readonly Entity[]): Promise<Positions> {
  const value = readLayouts()[await digest(scope)];
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  const saved = value as Record<string, unknown>;
  const entries = await Promise.all(entities.map(async entity => {
    const point = saved[await digest(entity.id)];
    if (point && typeof point === "object" && "x" in point && "y" in point &&
      typeof point.x === "number" && Math.abs(point.x) <= 1_000_000 &&
      typeof point.y === "number" && Math.abs(point.y) <= 1_000_000) {
      return [[entity.id, { x: point.x, y: point.y }] as const];
    }
    return [];
  }));
  return Object.fromEntries(entries.flat());
}
