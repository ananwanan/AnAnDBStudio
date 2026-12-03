// @vitest-environment jsdom
import { expect, it } from "vitest";
import type { SqliteSchemaObject } from "@/services/ipc-contract";
import { svgDiagram } from "./export-diagram";
import { arrangeEntities, entityId, graphBounds, remoteGraph, sqliteGraph } from "./graph";

function table(name: string, column: string, primaryKeyPosition: number): SqliteSchemaObject {
  return {
    kind: "table", name, tableName: name,
    columns: [{ name: column, cid: 0, declaredType: "INTEGER", primaryKeyPosition, notNull: true, defaultSql: null, hidden: 0 }],
  };
}

it("uses actual SQLite foreign keys and resolves implicit composite parent columns in order", () => {
  const parent = table("Parent", "a", 1);
  const child = table("<child>", "a", 0);
  const graph = sqliteGraph({
    schema: "main",
    objects: [
      { ...parent, columns: [...parent.columns, { ...parent.columns[0], name: "b", cid: 1, primaryKeyPosition: 2 }] },
      { ...child, columns: [...child.columns, { ...child.columns[0], name: "b", cid: 1 }],
        foreignKeys: [1, 0].map(position => ({
          id: 0, position, sourceColumn: position ? "b" : "a", targetTable: "parent",
          targetColumn: null, onDelete: "NO ACTION", onUpdate: "NO ACTION", matchType: "NONE",
        })),
      },
      table("sqlite_sequence", "name", 0),
    ],
  });
  expect(graph.entities).toHaveLength(2);
  expect(graph.relationships[0]).toMatchObject({
    source: entityId("main", "<child>"), target: entityId("main", "Parent"),
    sourceColumns: ["a", "b"], targetColumns: ["a", "b"],
  });
  const positions = arrangeEntities(graph);
  expect(positions[graph.entities[0].id].x).toBeLessThan(positions[graph.entities[1].id].x);
  expect(graphBounds(graph.entities, positions).width).toBeGreaterThan(530);
  const document = svgDiagram(graph, positions);
  expect(document).toContain("&lt;child&gt;");
  expect(document).not.toContain("<child>");
  const relationship = { ...graph.relationships[0], id: "logical", logical: true as const };
  const withLogical = svgDiagram({ ...graph, relationships: [...graph.relationships, relationship] }, positions);
  expect(withLogical).toContain('stroke-dasharray="7 5"');
});

it("keeps namesakes in different schemas distinct and renders cross-schema foreign keys", () => {
  const column = { name: "id", typeName: "int", primaryKeyPosition: 1 };
  const graph = remoteGraph({ objects: [
    { namespace: "a", name: "test", kind: "table", columns: [column], foreignKeys: [{
      name: "constraint", targetNamespace: "b", targetTable: "test", sourceColumns: ["id"], targetColumns: ["id"],
    }] },
    { namespace: "b", name: "test", kind: "table", columns: [column], foreignKeys: [] },
  ] });
  expect(new Set(graph.entities.map(entity => entity.id)).size).toBe(2);
  expect(graph.relationships[0]).toMatchObject({ source: entityId("a", "test"), target: entityId("b", "test") });
});
