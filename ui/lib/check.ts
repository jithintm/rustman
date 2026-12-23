import type { Assertion, Extract, HttpResponse, Source, TestResult } from "@/types";

const EVERY = Symbol("every");
type Part = string | number | typeof EVERY;
function parsePath(path: string): Part[] | null {
  const parts: Part[] = [];
  let rest = path.trim().replace(/^\$/, "");
  if (rest && !/^[.[]/.test(rest)) rest = `.${rest}`;
  while (rest) {
    const m = /^\.([^.[\]]+)|^\[(\d+|\*)\]|^\["((?:[^"\\]|\\.)*)"\]|^\['((?:[^'\\]|\\.)*)'\]/.exec(rest);
    if (!m) return null;
    if (m[1] !== undefined) parts.push(m[1]);
    else if (m[2] !== undefined) parts.push(m[2] === "*" ? EVERY : Number(m[2]));
    else parts.push((m[3] ?? m[4]).replace(/\\(.)/g, "$1"));
    rest = rest.slice(m[0].length);
  }
  return parts;
}
/** JSONPath subset: $.a.b[0]["c d"][*]. Returns every match. Throws on a malformed path. */
export function jsonPath(root: unknown, path: string): unknown[] {
  const parts = parsePath(path);
  if (!parts) throw new Error(`"${path}" is not a valid path. Try $.data[0].id`);
  return parts.reduce<unknown[]>((found, part) => found.flatMap((v) => {
    if (v === null || typeof v !== "object") return [];
    if (part === EVERY) return Object.values(v);
    return Object.hasOwn(v, part) ? [(v as Record<string | number, unknown>)[part]] : [];
  }), [root]);
}
/** JSON.parse that keeps integers too big for a JS number as their original digits. Older WebKit gives a reviver no source text, so they are quoted first. */
export const parseJson = (text: string): unknown =>
  JSON.parse(!/\d{16}/.test(text) ? text : text.replace(/"(?:\\.|[^"\\])*"|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g, (m) => (/^-?\d{16,}$/.test(m) && !Number.isSafeInteger(Number(m)) ? `"${m}"` : m)));
const show = (v: unknown) => (typeof v === "string" ? v : JSON.stringify(v));

/** undefined means the value is not there. */
export function read(res: HttpResponse, source: Source, path: string): string | undefined {
  if (source === "status") return String(res.status);
  if (source === "time") return String(res.totalMs);
  if (source === "header") return res.headers.filter(([k]) => k.toLowerCase() === path.trim().toLowerCase()).map(([, v]) => v).join(", ") || undefined;
  if (!path.trim()) return res.body;
  let json: unknown;
  try { json = parseJson(res.body); } catch { throw new Error("The response body is not JSON."); }
  const hits = jsonPath(json, path);
  return hits.length === 0 ? undefined : hits.length === 1 ? show(hits[0]) : JSON.stringify(hits);
}
const numeric = (test: (a: number, b: number) => boolean) => (a: string | undefined, b: string) => !!a?.trim() && !!b.trim() && test(Number(a), Number(b));
const OPS: Record<Assertion["op"], [string, (a: string | undefined, b: string) => boolean]> = {
  equals: ["equals", (a, b) => a === b], notEquals: ["does not equal", (a, b) => a !== b], contains: ["contains", (a, b) => a !== undefined && a.includes(b)],
  exists: ["exists", (a) => a !== undefined], lessThan: ["is less than", numeric((a, b) => a < b)], greaterThan: ["is greater than", numeric((a, b) => a > b)],
};
export const describe = (a: Pick<Assertion, "source" | "path" | "op" | "value">) =>
  [a.source === "body" ? `body ${a.path}`.trim() : a.source === "header" ? `header ${a.path}` : a.source, OPS[a.op][0], a.op === "exists" ? "" : a.value].filter(Boolean).join(" ");

export function runTests(assertions: Assertion[], res: HttpResponse, fill: (s: string) => string = (s) => s): TestResult[] {
  return assertions.filter((a) => a.enabled).map((a) => {
    if (!OPS[a.op]) return { id: a.id, label: "Unknown comparison", pass: false, detail: `"${a.op}" is not supported. Choose another one.` };
    const want = fill(a.value), label = describe({ ...a, value: want });
    try {
      const got = read(res, a.source, a.path), pass = OPS[a.op][1](got, want);
      return { id: a.id, label, pass, detail: pass ? "" : got === undefined ? "Not found in the response" : `Got ${got.length > 200 ? `${got.slice(0, 200)}…` : got}` };
    } catch (e) { return { id: a.id, label, pass: false, detail: (e as Error).message }; }
  });
}
export function runExtracts(extracts: Extract[], res: HttpResponse): { variable: string; value: string }[] {
  return extracts.filter((x) => x.enabled && x.variable.trim()).flatMap((x) => {
    try { const value = read(res, x.source, x.path); return value === undefined ? [] : [{ variable: x.variable.trim(), value }]; } catch { return []; }
  });
}
