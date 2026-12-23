import { describe, expect, it } from "vitest";
import { add, blankLike, convert, freeKey, parse, remove, setKey, setValue, type Node } from "./jsonform";

const body = `{
  // who buys
  "name": "Ann", // first name
  "id": 12345678901234567890,
  "total": {{amount}},
  "paid": true,
  "lines": [
    { "sku": "A", "count": 2 },
  ],
  "note": null
}`;
const at = (node: Node, ...path: (string | number)[]): Node => path.reduce<Node>((n, p) => (typeof p === "number" ? n.children[p] : n.children.find((c) => c.key === p)!).node, node);
const plain = (text: string) => JSON.parse(text.replace(/\/\/.*|\/\*[\s\S]*?\*\//g, "").replace(/\{\{\w+\}\}/g, "0").replace(/,(?=\s*[}\]])/g, ""));

describe("the body form", () => {
  it("reads comments, variables, trailing commas and long numbers", () => {
    const root = parse(body)!;
    expect(root.children.map((c) => [c.key, c.node.kind])).toEqual([["name", "text"], ["id", "number"], ["total", "variable"], ["paid", "boolean"], ["lines", "list"], ["note", "null"]]);
    expect(at(root, "id").value).toBe("12345678901234567890");
  });
  it("changes one value and leaves every other character alone", () => {
    expect(setValue(body, at(parse(body)!, "name"), '"Bo"')).toBe(body.replace('"Ann"', '"Bo"'));
    expect(setValue(body, at(parse(body)!, "lines", 0, "count"), "3")).toBe(body.replace('"count": 2', '"count": 3'));
    expect(setKey(body, parse(body)!.children[1], 'a "b"')).toBe(body.replace('"id"', '"a \\"b\\""'));
  });
  it("adds to groups and lists, empty, on one line, or with a trailing comma", () => {
    expect(add("{}", parse("{}")!, '""', "a")).toBe('{\n  "a": ""\n}');
    expect(add('{"a":1}', parse('{"a":1}')!, "2", "b")).toBe('{"a":1, "b": 2}');
    expect(add("[1]", parse("[1]")!, "2")).toBe("[1, 2]");
    const lines = at(parse(body)!, "lines"), more = add(body, lines, blankLike(lines.children[0].node));
    expect(plain(more).lines).toEqual([{ sku: "A", count: 2 }, { sku: "", count: 0 }]);
    expect(more).toContain("// who buys");
    expect(add("{ /* later */ }", parse("{ /* later */ }")!, "1", "a")).toContain("/* later */");
    // A line comment must not swallow what is added.
    const noted = '{\n  "a": 1 // one\n}';
    expect(plain(add(noted, parse(noted)!, "2", "b"))).toEqual({ a: 1, b: 2 });
    const open = "{ // todo\n}";
    expect(plain(add(open, parse(open)!, "2", "b"))).toEqual({ b: 2 });
  });
  it("removes any item and stays valid", () => {
    const all = plain(body);
    parse(body)!.children.forEach((c, i) => {
      const { [c.key]: _, ...rest } = all;
      expect(plain(remove(body, parse(body)!, i)), c.key).toEqual(rest);
    });
    for (const text of ["[1]", "[1,]", "[1, 2, 3]", "[1 /* a */, 2 // b\n, 3]", "[\n  1, // one\n  2, // two\n  3 // three\n]"]) {
      const list = parse(text)!;
      list.children.forEach((_, i) => { const out = remove(text, list, i); expect(parse(out)!.children.map((c) => c.node.value), `${text} minus ${i} is ${out}`).toEqual(list.children.filter((__, j) => j !== i).map((c) => c.node.value)); });
    }
  });
  it("says where the text cannot be read, and never guesses", () => {
    expect(parse("  ")).toBeNull();
    for (const bad of ["{", '{"a" 1}', '{"a":1 "b":2}', "[1] x", "{a:1}", '"open', "01", "[,]", "/* open"]) expect(() => parse(bad), bad).toThrow();
    expect(() => parse('{\n"a": oops\n}')).toThrow(/line 2/);
    expect(() => parse(`[${"1,".repeat(5000)}1]`)).toThrow(/too long/);
  });
  it("keeps what a value says when its kind changes", () => {
    const n = (text: string) => parse(text)!;
    expect([convert(n('"12"'), "number"), convert(n("12"), "text"), convert(n('"yes"'), "boolean"), convert(n('"x"'), "number"), convert(n("{{id}}"), "text"), convert(n("[1]"), "text")]).toEqual(["12", '"12"', "true", "0", '"{{id}}"', '""']);
    expect(freeKey(n('{"field":1,"field2":1}'))).toBe("field3");
  });
});
