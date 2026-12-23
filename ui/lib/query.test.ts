import { expect, test } from "vitest";
import { row } from "./make";
import { joinQuery, pullQuery, splitQuery } from "./query";

const pairs = (rows: { key: string; value: string }[]) => rows.map((r) => [r.key, r.value]);

test("a typed query becomes rows and is shown again", () => {
  const s = splitQuery("https://dummyjson.com/products?limit=5&skip=10#top", []);
  expect(s.url).toBe("https://dummyjson.com/products#top");
  expect(pairs(s.params)).toEqual([["limit", "5"], ["skip", "10"]]);
  expect(joinQuery(s.url, s.params)).toBe("https://dummyjson.com/products?limit=5&skip=10#top");
});
test("an edit keeps its row, and rows that are off stay", () => {
  const a = row("limit", "5"), off = { ...row("debug", "1"), enabled: false }, b = row("skip", "1");
  expect(joinQuery("x.test", [a, off, b])).toBe("x.test?limit=5&skip=1");
  const s = splitQuery("x.test?limit=50&skip=1", [a, off, b]);
  expect(s.params).toEqual([{ ...a, value: "50" }, off, b]);
  expect(splitQuery("x.test?limt=5&skip=1", [a, off, b]).params[0]).toEqual({ ...a, key: "limt" });
  expect(splitQuery("x.test", [a, off, b]).params).toEqual([off]);
  const all = [a, off, b];
  expect(splitQuery("x.test?limit=5&skip=1", all).params).toBe(all);
});
test("bare keys and unfinished text stay in the URL", () => {
  expect(splitQuery("x.test?flag&a=1&=2", [])).toMatchObject({ url: "x.test?flag&=2", params: [{ key: "a", value: "1" }] });
  expect(splitQuery("x.test?", [])).toEqual({ url: "x.test", params: [] });
});
test("special characters keep their meaning", () => {
  expect(joinQuery("x.test", [row("a=b", "1&2 #+=")])).toBe("x.test?a%3Db=1%262%20%23%2B=");
  expect(pairs(splitQuery("x.test?q=a+b&r=%26", []).params)).toEqual([["q", "a b"], ["r", "%26"]]);
  expect(joinQuery("{{base}}/x", [row("t", "{{my token}}")])).toBe("{{base}}/x?t={{my token}}");
});
test("a saved URL shows its query as rows first", () => {
  const p = [row("b", "2")], s = pullQuery("x.test?a=1&flag", p);
  expect(s.url).toBe("x.test?flag");
  expect(pairs(s.params)).toEqual([["a", "1"], ["b", "2"]]);
  expect(pullQuery("x.test?flag", p).params).toBe(p);
});
