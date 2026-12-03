// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { forgetRemoteCatalog, recordRemoteCatalog, useRemoteCatalogs } from "./remote-catalogs";

afterEach(cleanup);

it("keeps a bounded in-memory catalog index and releases disconnected catalogs", () => {
  const { result } = renderHook(useRemoteCatalogs);
  act(() => {
    for (let index = 0; index < 10; index++) {
      recordRemoteCatalog(String(index), { namespaces: [`scope_${index}`], objects: [] });
    }
  });
  expect([...result.current.keys()]).toEqual(["2", "3", "4", "5", "6", "7", "8", "9"]);
  act(() => recordRemoteCatalog("2", { namespaces: ["refreshed"], objects: [] }));
  expect([...result.current.keys()].at(-1)).toBe("2");
  act(() => forgetRemoteCatalog("2"));
  expect(result.current.has("2")).toBe(false);
  expect(Object.keys(localStorage)).toHaveLength(0);
});
