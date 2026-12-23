// What changed between two JSON responses, field by field.
import { kindOf, textOf } from "./pick";

export interface Change { path: string; kind: "added" | "removed" | "changed"; before?: string; after?: string }
export const MAX_CHANGES = 1000;
const NAMES = ["id", "_id", "uuid", "guid", "key", "slug", "sku", "code"];

/** A field that tells the items of both lists apart, so an insert does not mark every later item as changed. */
function identity(a: unknown[], b: unknown[]): string | null {
  const unique = (list: unknown[], k: string) => {
    const seen = new Set<string>();
    return list.every((x) => { const v = kindOf(x) === "object" ? (x as Record<string, unknown>)[k] : undefined; if (!["text", "number"].includes(kindOf(v))) return false; const t = textOf(v); return !seen.has(t) && !!seen.add(t); });
  };
  return a.length && b.length ? NAMES.find((k) => unique(a, k) && unique(b, k)) ?? null : null;
}
const short = (v: unknown) => { const t = kindOf(v) === "text" ? JSON.stringify(v) : textOf(v); return t.length > 300 ? `${t.slice(0, 300)}…` : t; };

export function diff(before: unknown, after: unknown): { changes: Change[]; more: boolean } {
  const changes: Change[] = [];
  let more = false;
  const add = (c: Change) => { if (changes.length < MAX_CHANGES) changes.push(c); else more = true; };
  const walk = (a: unknown, b: unknown, path: string, depth: number) => {
    if (more) return;
    const ka = kindOf(a), kb = kindOf(b);
    if (ka === kb && ka === "object" && depth < 200) {
      const x = a as Record<string, unknown>, y = b as Record<string, unknown>, at = (k: string) => (path ? `${path} › ${k}` : k);
      for (const k of Object.keys(x)) if (Object.hasOwn(y, k)) walk(x[k], y[k], at(k), depth + 1); else add({ path: at(k), kind: "removed", before: short(x[k]) });
      for (const k of Object.keys(y)) if (!Object.hasOwn(x, k)) add({ path: at(k), kind: "added", after: short(y[k]) });
    } else if (ka === kb && ka === "list" && depth < 200) {
      const x = a as unknown[], y = b as unknown[], by = identity(x, y);
      if (by) {
        const key = (v: unknown) => textOf((v as Record<string, unknown>)[by]), old = new Map(x.map((v) => [key(v), v])), now = new Set(y.map(key)), at = (k: string) => `${path || "item"} (${by} ${k})`;
        for (const v of x) if (!now.has(key(v))) add({ path: at(key(v)), kind: "removed", before: short(v) });
        for (const v of y) if (old.has(key(v))) walk(old.get(key(v)), v, at(key(v)), depth + 1); else add({ path: at(key(v)), kind: "added", after: short(v) });
      } else for (let i = 0; i < Math.max(x.length, y.length); i++) {
        const at = `${path || "item"} ${i + 1}`;
        if (i >= y.length) add({ path: at, kind: "removed", before: short(x[i]) }); else if (i >= x.length) add({ path: at, kind: "added", after: short(y[i]) }); else walk(x[i], y[i], at, depth + 1);
      }
    } else if (ka !== kb || textOf(a) !== textOf(b)) add({ path: path || "Whole response", kind: "changed", before: short(a), after: short(b) });
  };
  walk(before, after, "", 0);
  return { changes, more };
}
