import type { SqliteSchemaSnapshot } from "@/services/ipc-contract";

export interface EntityColumn {
  name: string;
  typeName: string;
  primaryKeyPosition: number | null;
}

export interface Entity {
  id: string;
  namespace: string;
  name: string;
  columns: readonly EntityColumn[];
}

export interface Relationship {
  id: string;
  source: string;
  target: string;
  sourceColumns: readonly string[];
  targetColumns: readonly (string | null)[];
  logical?: true;
}

export interface EntityGraph {
  entities: Entity[];
  relationships: Relationship[];
}

export interface Point { x: number; y: number }
export interface Bounds extends Point { width: number; height: number }
export type Positions = Readonly<Record<string, Point>>;

export const NODE_WIDTH = 264;
export const HEADER_HEIGHT = 38;
export const COLUMN_HEIGHT = 22;

export function entityId(namespace: string, name: string) {
  return JSON.stringify([namespace, name]);
}

export function sqliteGraph(snapshot: SqliteSchemaSnapshot): EntityGraph {
  const tables = snapshot.objects.filter(object => object.kind === "table" &&
    !object.name.toLowerCase().startsWith("sqlite_") && object.tableOptions?.tableType !== "shadow");
  const entities = tables.map(table => ({
    id: entityId(snapshot.schema, table.name),
    name: table.name,
    namespace: snapshot.schema,
    columns: table.columns.map(column => ({
      name: column.name,
      typeName: column.declaredType,
      primaryKeyPosition: column.primaryKeyPosition || null,
    })),
  }));
  // SQLite folds ASCII identifier case even when names are quoted.
  const fold = (name: string) => name.replace(/[A-Z]/g, char => char.toLowerCase());
  const byName = new Map(entities.map(entity => [fold(entity.name), entity]));
  const relationships: Relationship[] = [];
  for (const table of tables) {
    const byKey = new Map<number, NonNullable<typeof table.foreignKeys>[number][]>();
    for (const foreign of table.foreignKeys ?? []) {
      const group = byKey.get(foreign.id) ?? [];
      group.push(foreign);
      byKey.set(foreign.id, group);
    }
    const source = entityId(snapshot.schema, table.name);
    for (const [key, items] of byKey) {
      const ordered = items.sort((a, b) => a.position - b.position);
      const target = byName.get(fold(ordered[0].targetTable));
      if (!target) continue;
      relationships.push({
        id: JSON.stringify([source, key]),
        source,
        target: target.id,
        sourceColumns: ordered.map(item => item.sourceColumn),
        targetColumns: ordered.map(item => item.targetColumn ??
          target.columns.find(column => column.primaryKeyPosition === item.position + 1)?.name ?? null),
      });
    }
  }
  return { entities, relationships };
}

// This contract also accepts PostgreSQL and MySQL catalog snapshots.
export interface RemoteEntitySnapshot {
  objects: readonly {
    namespace: string;
    name: string;
    kind: string;
    columns: readonly EntityColumn[];
    foreignKeys: readonly {
      name: string;
      targetNamespace: string;
      targetTable: string;
      sourceColumns: readonly string[];
      targetColumns: readonly string[];
    }[];
  }[];
}

export function remoteGraph(snapshot: RemoteEntitySnapshot): EntityGraph {
  const tables = snapshot.objects.filter(object => object.kind.toLowerCase() === "table");
  const entities = tables.map(table => ({
    id: entityId(table.namespace, table.name),
    namespace: table.namespace,
    name: table.name,
    columns: table.columns,
  }));
  const ids = new Set(entities.map(entity => entity.id));
  const relationships = tables.flatMap(table => {
    const source = entityId(table.namespace, table.name);
    return table.foreignKeys.flatMap<Relationship>(foreignKey => {
      const target = entityId(foreignKey.targetNamespace, foreignKey.targetTable);
      return ids.has(target) ? [{
        id: JSON.stringify([source, foreignKey.name]),
        source,
        target,
        sourceColumns: foreignKey.sourceColumns,
        targetColumns: foreignKey.targetColumns,
      }] : [];
    });
  });
  return { entities, relationships };
}

export function nodeHeight(entity: Entity): number {
  return HEADER_HEIGHT + Math.max(entity.columns.length, 1) * COLUMN_HEIGHT + 6;
}

export function arrangeEntities(graph: EntityGraph): Positions {
  const children = new Map<string, string[]>();
  const parents = new Map(graph.entities.map(entity => [entity.id, 0]));
  for (const { source, target } of graph.relationships) {
    if (source === target || !parents.has(source) || !parents.has(target)) continue;
    const list = children.get(target) ?? [];
    list.push(source);
    children.set(target, list);
    parents.set(source, (parents.get(source) ?? 0) + 1);
  }
  const queue = graph.entities.filter(entity => parents.get(entity.id) === 0).map(entity => entity.id);
  const layers = new Map<string, number>();
  for (let i = 0; i < queue.length; i++) {
    const current = queue[i];
    for (const child of children.get(current) ?? []) {
      const pending = (parents.get(child) ?? 0) - 1;
      parents.set(child, pending);
      layers.set(child, Math.max(layers.get(child) ?? 0, Math.min(5, (layers.get(current) ?? 0) + 1)));
      if (pending === 0) queue.push(child);
    }
  }
  const freeWidth = Math.min(6, Math.max(1, Math.ceil(Math.sqrt(graph.entities.length))));
  const heightByLayer = new Map<number, number>();
  return Object.fromEntries(graph.entities.map((entity, index) => {
    // Place disconnected tables and unresolved cycles on the remaining grid.
    const related = children.has(entity.id) || (parents.get(entity.id) ?? 0) !== 0 || layers.has(entity.id);
    const layer = layers.get(entity.id) ?? (related ? 0 : index % freeWidth);
    const y = heightByLayer.get(layer) ?? 44;
    heightByLayer.set(layer, y + nodeHeight(entity) + 50);
    return [entity.id, { x: 44 + layer * (NODE_WIDTH + 90), y }];
  }));
}

export function graphBounds(entities: readonly Entity[], positions: Positions): Bounds {
  if (!entities.length) return { x: 0, y: 0, width: 800, height: 500 };
  let left = Infinity;
  let right = -Infinity;
  let top = Infinity;
  let bottom = -Infinity;
  for (const entity of entities) {
    const point = positions[entity.id] ?? { x: 0, y: 0 };
    left = Math.min(left, point.x);
    right = Math.max(right, point.x + NODE_WIDTH + 44);
    top = Math.min(top, point.y);
    bottom = Math.max(bottom, point.y + nodeHeight(entity));
  }
  return { x: left - 36, y: top - 36, width: right - left + 72, height: bottom - top + 72 };
}

export function relationshipCurve(
  relationship: Relationship,
  entities: ReadonlyMap<string, Entity>,
  positions: Positions,
): readonly [Point, Point, Point, Point] | null {
  const source = entities.get(relationship.source);
  const target = entities.get(relationship.target);
  const from = positions[relationship.source];
  const to = positions[relationship.target];
  if (!source || !target || !from || !to) return null;
  const sourceColumn = source.columns.findIndex(column => column.name === relationship.sourceColumns[0]);
  const targetColumn = target.columns.findIndex(column => column.name === relationship.targetColumns[0]);
  const row = (index: number) => index < 0 ? HEADER_HEIGHT / 2 : HEADER_HEIGHT + (index + 0.5) * COLUMN_HEIGHT;
  const ownTable = source.id === target.id;
  const towardRight = from.x <= to.x;
  const start = { x: from.x + (towardRight ? NODE_WIDTH : 0), y: from.y + row(sourceColumn) };
  const end = { x: to.x + (ownTable || !towardRight ? NODE_WIDTH : 0), y: to.y + row(targetColumn) };
  const step = (towardRight ? 1 : -1) * Math.max(37, Math.abs(start.x - end.x) / 2);
  return [start, { x: start.x + step, y: start.y }, {
    x: end.x + (ownTable ? step : -step),
    y: ownTable && start.y === end.y ? end.y - 34 : end.y,
  }, end];
}

export function abbreviate(value: string, limit: number) {
  const characters = Array.from(value, character => {
    const point = character.codePointAt(0) ?? 0;
    return point < 0x20 || point === 0xfffe || point === 0xffff ? "�" : character;
  });
  return characters.length > limit ? `${characters.slice(0, limit - 1).join("")}…` : characters.join("");
}
