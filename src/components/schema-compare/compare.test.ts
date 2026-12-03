import { expect, it } from "vitest";
import { compareSchemas, type CompareObject } from "./compare";

const left: CompareObject = {
  namespace: "left", kind: "table", name: "data", parent: null, definition: null, foreignKeys: [],
  columns: [{ name: "key", typeName: "bigint", nullable: false, primaryKeyPosition: 1, defaultSql: null }],
};

it("compares objects across selected schemas and detects material column and foreign key differences", () => {
  const right: CompareObject = {
    ...left, namespace: "right",
    foreignKeys: [{ targetTable: "users" }],
    columns: [{ ...left.columns[0], typeName: "decimal(25,4)" }],
  };
  const extra = { ...left, namespace: "right", kind: "index", name: "by_key" };
  const differences = compareSchemas({ objects: [left] }, { objects: [right, extra] }, {
    leftNamespace: "left", rightNamespace: "right",
  });
  expect(differences.find(diff => diff.right === right)).toMatchObject({
    left, right, columns: ["key"], aspects: ["外键"],
  });
  expect(differences.find(diff => diff.right === extra)).toMatchObject({ left: null, right: extra });
});
