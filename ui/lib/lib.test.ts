import { describe, expect, it } from "vitest";
import type { Assertion, Collection, HttpResponse, Item } from "@/types";
import { jsonPath, read, runTests } from "./check";
import { prettyJson } from "./format";
import * as make from "./make";
import * as tree from "./tree";
import { missing, scope } from "./vars";

describe("jsonPath", () => {
  const data = { items: [{ id: 1, "c d": "x" }, { id: 2 }], map: { a: 1, b: 2 }, "*": "star", "a.b": 3 };
  it("reads keys, indexes and wildcards", () => {
    expect(jsonPath(data, "$")).toEqual([data]);
    expect(jsonPath(data, "$.items[1].id")).toEqual([2]);
    expect(jsonPath(data, "items[0].id")).toEqual([1]);
    expect(jsonPath(data, "$.items[*].id")).toEqual([1, 2]);
    expect(jsonPath(data, "$.map[*]")).toEqual([1, 2]);
  });
  it("reads quoted keys", () => {
    expect(jsonPath(data, '$.items[0]["c d"]')).toEqual(["x"]);
    expect(jsonPath(data, "$['a.b']")).toEqual([3]);
  });
  it("treats a quoted star as a key, not a wildcard", () => expect(jsonPath(data, '$["*"]')).toEqual(["star"]));
  it("returns nothing for absent or inherited keys", () => {
    expect(jsonPath(data, "$.nope.id")).toEqual([]);
    expect(jsonPath(data, "$.toString")).toEqual([]);
  });
  it("throws on a malformed path", () => {
    for (const path of ["$.items[", "$..id", "$.items[x]", '$["open]']) expect(() => jsonPath(data, path), path).toThrow(/not a valid path/);
  });
});

const response: HttpResponse = {
  id: "r", status: 200, statusText: "OK", httpVersion: "HTTP/2", url: "https://x.test/", headers: [["X-Tag", "a"], ["x-tag", "b"]], requestHeaders: [],
  body: '{"total":571.2,"name":"Ada","empty":"","none":null}', pretty: null, truncated: false, isBinary: false, imageBase64: null, contentType: "application/json", sizeBytes: 50, ttfbMs: 5, totalMs: 9,
};
const passes = (source: Assertion["source"], path: string, op: Assertion["op"], value = "") =>
  runTests([{ id: "a", enabled: true, source, path, op, value }], response)[0].pass;

describe("assertions", () => {
  it("equals and notEquals", () => {
    expect(passes("status", "", "equals", "200")).toBe(true);
    expect(passes("status", "", "equals", "201")).toBe(false);
    expect(passes("body", "$.name", "notEquals", "Bob")).toBe(true);
    expect(passes("body", "$.name", "notEquals", "Ada")).toBe(false);
    expect(passes("body", "$.none", "equals", "null")).toBe(true);
  });
  it("contains, including joined duplicate headers", () => {
    expect(passes("header", "x-tag", "contains", "a, b")).toBe(true);
    expect(passes("body", "", "contains", "Ada")).toBe(true);
    expect(passes("body", "$.gone", "contains", "")).toBe(false);
  });
  it("exists", () => {
    expect(passes("body", "$.empty", "exists")).toBe(true);
    expect(passes("body", "$.gone", "exists")).toBe(false);
    expect(passes("header", "nope", "exists")).toBe(false);
  });
  it("lessThan and greaterThan compare numbers, not text", () => {
    expect(passes("body", "$.total", "greaterThan", "60")).toBe(true);
    expect(passes("body", "$.total", "lessThan", "1000")).toBe(true);
    expect(passes("time", "", "lessThan", "10")).toBe(true);
    expect(passes("time", "", "greaterThan", "10")).toBe(false);
    expect(passes("body", "$.name", "greaterThan", "1")).toBe(false);
  });
  it("never passes a numeric comparison on an empty or missing actual value", () => {
    expect(passes("body", "$.empty", "lessThan", "1")).toBe(false);
    expect(passes("body", "$.empty", "greaterThan", "-1")).toBe(false);
    expect(passes("body", "$.gone", "lessThan", "1")).toBe(false);
  });
  it("never passes a numeric comparison against an empty expected value", () => {
    expect(passes("body", "$.total", "greaterThan", "")).toBe(false);
    expect(passes("body", "$.total", "lessThan", " ")).toBe(false);
  });
  it("skips disabled assertions and reports a bad body", () => {
    expect(runTests([{ id: "a", enabled: false, source: "status", path: "", op: "exists", value: "" }], response)).toEqual([]);
    const [result] = runTests([{ id: "a", enabled: true, source: "body", path: "$.a", op: "exists", value: "" }], { ...response, body: "nope" });
    expect(result).toMatchObject({ pass: false, detail: "The response body is not JSON." });
  });
});

const req = (id: string): Item => ({ ...make.request({ id, name: id }), kind: "request" });
const dir = (id: string, items: Item[] = [], mode: "inherit" | "bearer" | "basic" = "inherit"): Item => ({ ...make.folder(id), id, items, auth: make.auth(mode), kind: "folder" });
const col = (items: Item[]): Collection[] => [{ ...make.collection("c"), id: "c", auth: make.auth("apiKey"), items }];
const ids = (items: Item[]): unknown[] => items.map((i) => (i.kind === "folder" ? [i.id, ids(i.items)] : i.id));

describe("tree", () => {
  const start = () => col([dir("f", [dir("g", [req("deep")]), req("x")]), req("y"), req("z")]);
  it("refuses to move a folder into itself or its descendants", () => {
    const c = start();
    expect(tree.move(c, "f", "f")).toBe(c);
    expect(tree.move(c, "f", "g")).toBe(c);
  });
  it("reorders within the same parent", () => {
    expect(ids(tree.move(start(), "z", "c", "f")[0].items)).toEqual(["z", ["f", [["g", ["deep"]], "x"]], "y"]);
    expect(ids(tree.move(start(), "f", "c")[0].items)).toEqual(["y", "z", ["f", [["g", ["deep"]], "x"]]]);
    expect(ids(tree.move(start(), "x", "f", "g")[0].items)[0]).toEqual(["f", ["x", ["g", ["deep"]]]]);
  });
  it("keeps the item when the target parent does not exist", () => expect(tree.find(tree.move(start(), "y", "missing"), "y")).not.toBeNull());
  it("inserts before a sibling, else at the end", () => {
    expect(ids(tree.insert(start(), "c", req("n"), "y")[0].items).slice(1)).toEqual(["n", "y", "z"]);
    expect(ids(tree.insert(start(), "g", req("n"), "deep")[0].items)[0]).toEqual(["f", [["g", ["n", "deep"]], "x"]]);
    expect(ids(tree.insert(start(), "g", req("n"), "absent")[0].items)[0]).toEqual(["f", [["g", ["deep", "n"]], "x"]]);
  });
  it("removes nested items without touching the original", () => {
    const c = start();
    expect(tree.find(tree.remove(c, "deep"), "deep")).toBeNull();
    expect(tree.find(tree.remove(c, "g"), "deep")).toBeNull();
    expect(tree.find(c, "deep")).not.toBeNull();
  });
  it("uses the nearest auth", () => {
    const c = col([dir("outer", [dir("inner", [req("a")], "basic"), dir("plain", [req("b")])], "bearer"), req("top")]);
    const from = (id: string | null) => { const r = tree.effectiveAuth(c, id, make.auth()); return [r.auth.mode, r.from]; };
    expect(from("a")).toEqual(["basic", "inner"]);
    expect(from("b")).toEqual(["bearer", "outer"]);
    expect(from("top")).toEqual(["apiKey", "c"]);
    expect(from(null)).toEqual(["none", null]);
    expect(tree.effectiveAuth(c, "a", make.auth("none")).auth.mode).toBe("none");
  });
});

describe("prettyJson", () => {
  it("keeps number text, duplicate keys and key order", () => {
    expect(prettyJson('{"z":12345678901234567890,"a":1.0,"a":1e400}')).toBe('{\n  "z": 12345678901234567890,\n  "a": 1.0,\n  "a": 1e400\n}');
  });
  it("leaves strings alone, escaped quotes and punctuation included", () => {
    expect(prettyJson('["a \\"b\\" {,:}","\\\\"]')).toBe('[\n  "a \\"b\\" {,:}",\n  "\\\\"\n]');
  });
  it("keeps empty containers on one line", () => {
    expect(prettyJson('{"a":{},"b":[ \n ],"c":[{}]}')).toBe('{\n  "a": {},\n  "b": [],\n  "c": [\n    {}\n  ]\n}');
    expect(prettyJson(`{${" ".repeat(300)}}`)).toBe("{}");
  });
  it("returns null for invalid JSON", () => expect(prettyJson("{a:1}")).toBeNull());
});

describe("vars", () => {
  const collections: Collection[] = [{ ...make.collection("Api"), auth: make.auth("none"), variables: [make.row("host", "from-collection"), make.row("only", "c"), { ...make.row("off", "1"), enabled: false }], items: [req("r")] }];
  const env = { ...make.environment("Staging"), variables: [make.row(" host ", "from-env")] };
  it("lets the environment win over the collection", () => {
    const s = scope(collections, [env], env.id, "r");
    expect(s.get("host")).toMatchObject({ value: "from-env", from: "Staging" });
    expect(s.get("only")?.value).toBe("c");
    expect(s.has("off")).toBe(false);
    expect(scope(collections, [env], null, "r").get("host")?.value).toBe("from-collection");
  });
  it("lists undefined names once, ignoring built ins", () => {
    const s = scope(collections, [env], env.id, "r");
    expect(missing("{{host}}/{{ nope }}/{{nope}}/{{$uuid}}/{{off}}", s)).toEqual(["nope", "off"]);
    expect(missing("plain", s)).toEqual([]);
  });
});

describe("big integers", () => {
  it("are extracted digit for digit", () => {
    const res = { status: 200, totalMs: 1, headers: [], body: '{"id":12345678901234567890,"n":5,"f":1.5}' } as unknown as HttpResponse;
    expect(["$.id", "$.n", "$.f"].map((p) => read(res, "body", p))).toEqual(["12345678901234567890", "5", "1.5"]);
  });
});
