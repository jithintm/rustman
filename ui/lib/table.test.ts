import { expect, test } from "vitest";
import { arrange, cells, grid, lists, newView, part, pick, quick, tally, total, workbook, write } from "./table";

const data = { total: 194, products: [
  { id: 1, title: "Mascara", price: 9.99, size: { w: 15 }, tags: ["a", "b"], reviews: [{ by: "Ann" }, { by: "Bo" }] },
  { id: 2, title: "=HYPERLINK(1)", price: 19.99, size: null, tags: [], reviews: [{ by: "Cy" }] },
  { id: 10, title: "Pow|der", price: 100, size: { w: 9 }, tags: [], reviews: [] },
] };
const list = lists(data)[0].id, g = grid(data, list), view = newView(list);
const col = (name: string) => g.columns.find((c) => c.name === name)!.id;
const ids = (v: object) => arrange(g, { ...view, ...v }).rows.map((r) => r.get(col("id")));

test("finds the lists, joined ones after the others", () => {
  expect(lists(data).map((l) => [l.name, l.size]).slice(0, 2)).toEqual([["products", 3], ["products › reviews", 3]]);
  expect(lists([1, 2])[0]).toMatchObject({ name: "All items", size: 2 });
  expect(lists({ a: 1, b: { c: 2 } })).toMatchObject([{ name: "Fields", size: 2 }]);
  expect(lists(5)).toEqual([]);
});
test("nested fields become columns, without an empty one for the group", () => {
  expect(g.columns.map((c) => c.name)).toEqual(["id", "title", "price", "size › w", "tags", "reviews"]);
  expect(grid([1, "x"], "[]").columns.map((c) => c.name)).toEqual(["Value"]);
  expect(grid({ a: 1, b: { c: 2 } }, "fields").rows).toHaveLength(2);
});
test("search, conditions and sorting work together", () => {
  expect(ids({ search: "mas" })).toEqual([1]);
  expect(ids({ rules: [{ id: "r", field: col("price"), op: "more", value: "15" }] })).toEqual([2, 10]);
  expect(ids({ rules: [{ id: "r", field: col("price"), op: "more", value: "" }] })).toEqual([1, 2, 10]);
  expect(ids({ sort: { column: col("id"), down: true } })).toEqual([10, 2, 1]);
  expect(ids({ sort: { column: col("size › w"), down: true } })).toEqual([1, 10, 2]);
  // A hidden column is not searched.
  expect(ids({ search: "mas", hidden: [col("title")] })).toEqual([]);
});
test("copies only what is shown, and never a live formula", () => {
  const shown = arrange(g, { ...view, hidden: g.columns.filter((c) => !["id", "title"].includes(c.name)).map((c) => c.id) });
  expect(write(shown, "sheet")).toBe("id\ttitle\n1\tMascara\n2\t'=HYPERLINK(1)\n10\tPow|der");
  expect(write(shown, "markdown").split("\n")[4]).toBe("| 10 | Pow\\|der |");
  expect(JSON.parse(write(shown, "json"))[0]).toEqual({ id: 1, title: "Mascara" });
  expect(write(grid([{ a: 'x, "y"', b: -5, c: "-5", d: "+1 (555) 010" }], "[]"), "csv")).toBe('a,b,c,d\r\n"x, ""y""",-5,-5,+1 (555) 010');
});
test("values can be unticked, and other columns narrow the list", () => {
  expect(ids({ off: { [col("title")]: ["Mascara"] } })).toEqual([2, 10]);
  expect(tally(g, { ...view, off: { [col("title")]: ["Mascara"] } }, col("title"))).toHaveLength(3);
  expect(tally(g, { ...view, search: "mas" }, col("title"))).toEqual([{ value: "Mascara", count: 1 }]);
});
test("columns move and resize", () => {
  const out = arrange(g, { ...view, order: [col("price"), col("id")], widths: { [col("price")]: 200 } }).columns;
  expect(out.map((c) => c.name).slice(0, 3)).toEqual(["price", "id", "title"]);
  expect(out[0].width).toBe(200);
});
test("a block of cells is totalled and copied", () => {
  const block = part(arrange(g, view), { top: 0, bottom: 1, left: 0, right: 2 });
  expect(total(block)).toMatchObject({ cells: 6, numbers: 4, min: 1, max: 19.99 });
  expect(cells(block)).toBe("1\tMascara\t9.99\n2\t'=HYPERLINK(1)\t19.99");
  expect(cells(part(arrange(g, view), { top: 1, bottom: 1, left: 1, right: 1 }))).toBe("=HYPERLINK(1)");
});
test("Excel gets real numbers and lists as text", () => {
  expect(workbook("p", part(arrange(g, view), { top: 0, bottom: 0, left: 2, right: 4 })).rows).toEqual([[9.99, 15, '["a","b"]']]);
});
test("finds the main column and the labels, with the colors people expect", () => {
  const t = grid([{ id: 1, title: "A", status: "Out of Stock", ok: true }, { id: 2, title: "B", status: "In Stock", ok: false }, { id: 3, title: "C", status: "Other", ok: true }], "[]");
  expect(t.columns.find((c) => c.main)?.name).toBe("title");
  expect([...t.columns.find((c) => c.name === "status")!.tones!]).toEqual([["Out of Stock", "rose"], ["In Stock", "green"], ["Other", "violet"]]);
  expect(quick(t.columns)?.name).toBe("status");
  expect(g.columns.find((c) => c.name === "title")!.tones).toBeUndefined();
});
test("one-click labels show only what is picked", () => {
  const all = ["a", "b", "c"], one = pick(all, [], "a");
  expect(one).toEqual(["b", "c"]);
  expect(pick(all, one, "b")).toEqual(["c"]);
  expect(pick(all, one, "a")).toEqual([]);
  expect(pick(all, ["c"], "c")).toEqual([]);
});
