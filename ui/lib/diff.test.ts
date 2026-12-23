import { expect, test } from "vitest";
import { diff, MAX_CHANGES } from "./diff";

test("names each change by its place", () => {
  expect(diff({ total: 1, a: { b: "x" }, gone: null }, { total: 2, a: { b: "x" }, fresh: [1] }).changes).toEqual([
    { path: "total", kind: "changed", before: "1", after: "2" }, { path: "gone", kind: "removed", before: "null" }, { path: "fresh", kind: "added", after: "[1]" },
  ]);
  expect(diff({ a: 1, b: 2 }, { b: 2, a: 1 }).changes).toEqual([]);
  expect(diff(1, "1").changes).toEqual([{ path: "Whole response", kind: "changed", before: "1", after: '"1"' }]);
});
test("items with an id are matched by it, others by position", () => {
  const list = [{ id: 1, n: "a" }, { id: 2, n: "b" }];
  expect(diff({ items: list }, { items: [{ id: 9, n: "z" }, { id: 1, n: "a" }, { id: 2, n: "B" }] }).changes.map((c) => [c.kind, c.path])).toEqual([["added", "items (id 9)"], ["changed", "items (id 2) › n"]]);
  expect(diff(["a", "b"], ["a", "c", "d"]).changes.map((c) => [c.kind, c.path])).toEqual([["changed", "item 2"], ["added", "item 3"]]);
});
test("a huge difference is cut", () => {
  const out = diff({}, Object.fromEntries(Array.from({ length: 5000 }, (_, i) => [`k${i}`, i])));
  expect(out).toMatchObject({ more: true });
  expect(out.changes).toHaveLength(MAX_CHANGES);
});
