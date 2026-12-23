import { describe, expect, it } from "vitest";
import { apply, flatten, idOf, kindOf, label, rows, shape, tick, toggle, type Rule, type RuleOp, type Step } from "./pick";

const data = {
  total: 194, paging: { next: "/2", size: 3 },
  products: [
    { id: 1, title: "Mascara", price: 9.99, tags: ["beauty", "mascara"], size: { width: 15, depth: 8 }, reviews: [{ rating: 3 }, { rating: 5 }] },
    { id: 2, title: "Palette", price: 19.99, tags: ["beauty"], size: { width: 9, depth: 2 }, reviews: [{ rating: 1 }] },
    { id: 3, title: "Bed", price: 1899, tags: [], size: { width: 200, depth: 160 }, reviews: [], brand: "Annibale" },
  ],
};
const P = (...s: Step[]) => idOf(s), rule = (field: string, op: RuleOp, value = ""): Rule => ({ id: "r", field, op, value });
const run = (fields: string[], ...rules: Rule[]) => apply(data, { fields, rules }).value;
const ids = (...rules: Rule[]) => (run([P("products", null, "id")], ...rules) as { products: { id: number }[] }).products.map((p) => p.id);

describe("shape", () => {
  const root = shape(data);
  it("merges list items, fields that only some have included", () => {
    const products = rows(root).find((f) => f.name === "products")!;
    expect(products.size).toBe(3);
    expect(rows(products).map((f) => f.name)).toEqual(["id", "title", "price", "tags", "size", "reviews", "brand"]);
    expect(label(["products", null, "size", "width"])).toBe("products › size › width");
  });
  it("handles a list at the top, lists of lists and odd keys", () => {
    expect(rows(shape([{ a: 1 }, { b: 2 }])).map((f) => f.name)).toEqual(["a", "b"]);
    expect(flatten(shape({ "a.b": [[{ "*": 1 }]] })).map((f) => f.name)).toEqual(["a.b", "*"]);
    expect(rows(shape({ "x.y": 1, x: { y: 2 } }))).toHaveLength(2);
    expect(rows(shape("text"))).toEqual([]);
  });
});
describe("picking fields", () => {
  it("one field", () => expect(run([P("total")])).toEqual({ total: 194 }));
  it("several fields of every item", () => expect(run([P("products", null, "id"), P("products", null, "title")])).toEqual({ products: [{ id: 1, title: "Mascara" }, { id: 2, title: "Palette" }, { id: 3, title: "Bed" }] }));
  it("a top-level field with a nested one", () => expect(run([P("total"), P("products", null, "size", "width")])).toEqual({ total: 194, products: [{ size: { width: 15 } }, { size: { width: 9 } }, { size: { width: 200 } }] }));
  it("whole objects and lists", () => expect(run([P("paging")])).toEqual({ paging: data.paging }));
  it("nothing chosen shows everything, unchanged", () => expect(run([])).toBe(data));
  it("reports fields that are not there", () => expect(apply(data, { fields: [P("gone")], rules: [] }).empty).toBe(true));
  it("works on a list at the top", () => expect(apply([{ a: 1, b: 2 }, { b: 3 }], { fields: [P(null, "a")], rules: [] }).value).toEqual([{ a: 1 }]));
  it("keeps a key called __proto__", () => expect(JSON.stringify(apply(JSON.parse('{"__proto__":{"a":1},"b":2}'), { fields: [P("__proto__")], rules: [] }).value)).toBe('{"__proto__":{"a":1}}'));
});
describe("conditions", () => {
  it.each<[Rule, number[]]>([
    [rule(P("products", null, "price"), "less", "20"), [1, 2]], [rule(P("products", null, "price"), "more", "19.99"), [3]], [rule(P("products", null, "price"), "is", "19.990"), [2]],
    [rule(P("products", null, "title"), "contains", "PAL"), [2]], [rule(P("products", null, "title"), "isNot", "bed"), [1, 2]], [rule(P("products", null, "brand"), "exists"), [3]],
    [rule(P("products", null, "tags"), "is", "mascara"), [1]], [rule(P("products", null, "size", "width"), "more", "10"), [1, 3]], [rule(P("products", null, "reviews", null, "rating"), "less", "2"), [2]],
    [rule(P("products", null, "price"), "less", ""), [1, 2, 3]],
  ])("%j", (r, want) => expect(ids(r)).toEqual(want));
  it("all must hold, and counts are reported", () => {
    const rules = [rule(P("products", null, "price"), "less", "100"), rule(P("products", null, "tags"), "contains", "masc")];
    expect(ids(...rules)).toEqual([1]);
    expect(apply(data, { fields: [], rules })).toMatchObject({ kept: 1, of: 3 });
  });
  it("without chosen fields keeps the rest of the response", () => expect(run([], rule(P("products", null, "id"), "is", "3"))).toEqual({ ...data, products: [data.products[2]] }));
  it("may use a field that is not shown", () => expect(run([P("products", null, "title")], rule(P("products", null, "id"), "is", "3"))).toEqual({ products: [{ title: "Bed" }] }));
});
describe("ticking", () => {
  const root = shape(data), field = (id: string) => flatten(root).find((f) => f.id === id)!;
  it("unticking one field of a ticked parent keeps its siblings", () => {
    const picked = toggle(root, field(P("products", null, "size", "width")), [P("products")]);
    expect(tick(field(P("products", null, "size", "width")), picked)).toBe("off");
    expect(tick(field(P("products", null, "size", "depth")), picked)).toBe("on");
    expect(tick(field(P("products", null, "title")), picked)).toBe("on");
    expect(tick(field(P("products")), picked)).toBe("some");
  });
  it("ticking a parent replaces its children, and toggles back off", () => {
    const picked = toggle(root, field(P("products")), [P("products", null, "id"), P("total")]);
    expect(picked).toEqual([P("total"), P("products")]);
    expect(toggle(root, field(P("products")), picked)).toEqual([P("total")]);
  });
});
it("treats raw JSON numbers as numbers", () => {
  const raw = (JSON as unknown as { rawJSON?: (s: string) => unknown }).rawJSON;
  if (raw) { expect(kindOf(raw("12345678901234567890"))).toBe("number"); expect(JSON.stringify(apply({ id: raw("12345678901234567890"), b: 1 }, { fields: [P("id")], rules: [] }).value)).toBe('{"id":12345678901234567890}'); }
});
