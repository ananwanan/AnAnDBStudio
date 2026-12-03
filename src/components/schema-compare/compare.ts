import type { SqliteSchemaSnapshot } from "@/services/ipc-contract";

export interface CompareColumn {
  name: string;
  typeName: string;
  nullable: boolean;
  primaryKeyPosition: number | null;
  defaultSql: string | null;
  attributes?: unknown;
}

export interface CompareObject {
  namespace: string;
  name: string;
  kind: string;
  parent: string | null;
  definition: string | null;
  columns: readonly CompareColumn[];
  foreignKeys: unknown;
  attributes?: unknown;
}

export interface CompareSnapshot {
  objects: readonly CompareObject[];
}

export interface ObjectDifference {
  id: string;
  left: CompareObject | null;
  right: CompareObject | null;
  columns: string[];
  aspects: string[];
}

export function sqliteComparison(snapshot: SqliteSchemaSnapshot): CompareSnapshot {
  return {
    objects: snapshot.objects.filter(object => !object.name.toLowerCase().startsWith("sqlite_")
      && object.tableOptions?.tableType !== "shadow").map(object => ({
      namespace: snapshot.schema,
      name: object.name,
      kind: object.kind,
      parent: object.tableName,
      definition: object.ddl ?? null,
      foreignKeys: object.foreignKeys ?? [],
      attributes: [object.tableOptions ?? null, object.index ?? null],
      columns: object.columns.map(column => ({
        name: column.name,
        typeName: column.declaredType,
        nullable: !column.notNull,
        primaryKeyPosition: column.primaryKeyPosition || null,
        defaultSql: column.defaultSql,
        attributes: [column.cid, column.hidden, column.collation ?? null, column.autoIncrement ?? false],
      })),
    })),
  };
}

function foldAscii(name: string): string {
  return name.replace(/[A-Z]/g, letter => letter.toLowerCase());
}

export function compareSchemas(
  left: CompareSnapshot,
  right: CompareSnapshot,
  options: { leftNamespace?: string; rightNamespace?: string; sqliteNames?: boolean } = {},
): ObjectDifference[] {
  const fold = options.sqliteNames ? foldAscii : (name: string) => name;
  const collect = (snapshot: CompareSnapshot, namespace?: string): Map<string, CompareObject> =>
    new Map(snapshot.objects.filter(object => namespace === undefined || namespace === object.namespace).map(object => [
      JSON.stringify([namespace === undefined ? object.namespace : "", object.kind, object.parent ? fold(object.parent) : null, fold(object.name)]),
      object,
    ]));
  const source = collect(left, options.leftNamespace);
  const target = collect(right, options.rightNamespace);
  const ids = [...new Set([...source.keys(), ...target.keys()])].sort();
  return ids.flatMap<ObjectDifference>(id => {
    const left = source.get(id) ?? null;
    const right = target.get(id) ?? null;
    if (!left || !right) return [{ id, left, right, columns: [], aspects: [] }];
    const leftColumns = new Map(left.columns.map(column => [fold(column.name), column]));
    const rightColumns = new Map(right.columns.map(column => [fold(column.name), column]));
    const columns = [...new Set([...leftColumns.keys(), ...rightColumns.keys()])].flatMap(name => {
      const a = leftColumns.get(name);
      const b = rightColumns.get(name);
      return JSON.stringify(a) === JSON.stringify(b) ? [] : [a?.name ?? b?.name ?? name];
    });
    const aspects = [
      left.definition !== right.definition && "DDL",
      JSON.stringify(left.foreignKeys) !== JSON.stringify(right.foreignKeys) && "外键",
      JSON.stringify(left.attributes) !== JSON.stringify(right.attributes) && "选项与约束",
    ].filter((value): value is string => Boolean(value));
    if (columns.length === 0 && aspects.length === 0) return [];
    return [{ id, left, right, columns, aspects }];
  });
}
