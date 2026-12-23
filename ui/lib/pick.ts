// The visual JSON filter: tick fields to keep, add conditions to keep only some list items.
// The result keeps the shape of the original, so nested and top-level fields can be mixed freely.

/** A key, or null for "every item of this list". */
export type Step = string | null;
export type Kind = "object" | "list" | "text" | "number" | "boolean" | "null";
export interface Field { id: string; steps: Step[]; name: string; kinds: Set<Kind>; sample: string; /** Longest list seen here. */ size: number; children: Field[] }
export type RuleOp = "is" | "isNot" | "contains" | "more" | "less" | "exists";
export interface Rule { id: string; field: string; op: RuleOp; value: string }
export interface Picked { fields: string[]; rules: Rule[] }

export const idOf = (steps: Step[]) => JSON.stringify(steps);
const stepsOf = (id: string) => JSON.parse(id) as Step[];
const isRaw = (v: unknown) => !!(JSON as { isRawJSON?: (v: unknown) => boolean }).isRawJSON?.(v);
export function kindOf(v: unknown): Kind {
  if (v === null || v === undefined) return "null";
  if (isRaw(v)) return "number";
  if (Array.isArray(v)) return "list";
  return typeof v === "object" ? "object" : typeof v === "number" ? "number" : typeof v === "boolean" ? "boolean" : "text";
}
export const textOf = (v: unknown) => (typeof v === "string" ? v : isRaw(v) ? (v as { rawJSON: string }).rawJSON : JSON.stringify(v) ?? "");
/** products[].dimensions.width reads as "products › dimensions › width". */
export const label = (steps: Step[]) => steps.filter((s) => s !== null).join(" › ") || "Each item";

/** Every field that occurs, with the items of a list merged into one. */
export function shape(root: unknown): Field {
  const make = (steps: Step[]): Field => ({ id: idOf(steps), steps, name: steps.at(-1) ?? "", kinds: new Set(), sample: "", size: 0, children: [] });
  const index = new Map<string, Field>();
  const visit = (v: unknown, field: Field) => {
    const kind = kindOf(v);
    field.kinds.add(kind);
    const child = (step: Step) => {
      const key = `${field.id}${step === null ? "*" : `.${step}`}`;
      let f = index.get(key);
      if (!f) { f = make([...field.steps, step]); index.set(key, f); field.children.push(f); }
      return f;
    };
    if (kind === "list") { const items = v as unknown[]; field.size = Math.max(field.size, items.length); if (items.length) { const each = child(null); for (const item of items) visit(item, each); } }
    else if (kind === "object") for (const [k, inner] of Object.entries(v as object)) visit(inner, child(k));
    else if (!field.sample && kind !== "null") field.sample = textOf(v).slice(0, 60);
  };
  const top = make([]);
  visit(root, top);
  return top;
}
/** What the tree shows under a field: a list goes straight to the fields of its items. */
export function rows(field: Field): Field[] {
  return field.children.flatMap((c) => (c.steps.at(-1) === null ? rows(c) : [c]));
}
export const flatten = (field: Field): Field[] => rows(field).flatMap((f) => [f, ...flatten(f)]);

const startsWith = (steps: Step[], prefix: Step[]) => prefix.length <= steps.length && prefix.every((s, i) => s === steps[i]);
export type Tick = "on" | "off" | "some";
export function tick(field: Field, picked: string[]): Tick {
  const all = picked.map(stepsOf);
  if (all.some((p) => startsWith(field.steps, p))) return "on";
  return all.some((p) => startsWith(p, field.steps)) ? "some" : "off";
}
export function toggle(root: Field, field: Field, picked: string[]): string[] {
  if (tick(field, picked) !== "on") return [...picked.filter((p) => !startsWith(stepsOf(p), field.steps)), field.id];
  if (picked.includes(field.id)) return picked.filter((p) => p !== field.id);
  // A parent is ticked: untick it and tick everything in it except this field.
  const parent = picked.find((p) => startsWith(field.steps, stepsOf(p)))!, out = picked.filter((p) => p !== parent);
  const open = (f: Field) => { for (const c of rows(f)) if (c.id !== field.id) { if (startsWith(field.steps, c.steps)) open(c); else out.push(c.id); } };
  const start = parent === root.id ? root : flatten(root).find((f) => f.id === parent);
  if (start) open(start);
  return out;
}

export function values(v: unknown, steps: Step[]): unknown[] {
  if (!steps.length) return kindOf(v) === "list" ? (v as unknown[]) : [v];
  const [step, ...rest] = steps;
  if (step === null) return kindOf(v) === "list" ? (v as unknown[]).flatMap((i) => values(i, rest)) : [];
  return kindOf(v) === "object" && Object.hasOwn(v as object, step) ? values((v as Record<string, unknown>)[step], rest) : [];
}
const number = (s: string) => (s.trim() === "" ? NaN : Number(s));
export function passes(found: unknown[], { op, value }: Rule): boolean {
  if (op === "exists") return found.some((v) => v !== null);
  if (op === "isNot") return !passes(found, { op: "is", value } as Rule);
  const want = value.trim().toLowerCase();
  return found.some((v) => {
    const got = textOf(v).toLowerCase(), a = kindOf(v) === "number" ? number(got) : NaN, b = number(want);
    if (op === "contains") return got.includes(want);
    if (op === "is") return got === want || a === b;
    if (Number.isNaN(b) && kindOf(v) === "text") return op === "more" ? got > want : got < want; // dates and names
    const n = number(got);
    return op === "more" ? n > b : n < b;
  });
}
/** The list a condition thins out: the outermost one around its field. */
export const listOf = (steps: Step[]): Step[] | null => { const at = steps.indexOf(null); return at < 0 ? null : steps.slice(0, at); };
/** A half-typed condition is ignored instead of hiding everything. */
export const ready = (r: Rule) => !!r.field && (r.op === "exists" || r.value.trim() !== "");

const NOTHING = Symbol("nothing");
export interface Result { value: unknown; empty: boolean; /** Items kept by the conditions. */ kept: number; of: number }
export function apply(root: unknown, { fields, rules }: Picked): Result {
  const picks = fields.map(stepsOf), active = rules.filter(ready).map((r) => ({ rule: r, steps: stepsOf(r.field) })).filter((r) => listOf(r.steps));
  let kept = 0, of = 0;
  const walk = (v: unknown, at: Step[], whole: boolean): unknown => {
    whole ||= !picks.length || picks.some((p) => startsWith(at, p));
    const touched = active.some((r) => startsWith(listOf(r.steps)!, at));
    if (whole && !touched) return v;
    const kind = kindOf(v);
    if (!whole && !picks.some((p) => startsWith(p, at))) return NOTHING;
    if (kind === "list") {
      let items = v as unknown[];
      const mine = active.filter((r) => idOf(listOf(r.steps)!) === idOf(at));
      if (mine.length) { of += items.length; items = items.filter((i) => mine.every((r) => passes(values(i, r.steps.slice(at.length + 1)), r.rule))); kept += items.length; }
      return items.map((i) => walk(i, [...at, null], whole)).filter((i) => i !== NOTHING);
    }
    if (kind === "object") {
      const out: [string, unknown][] = [];
      for (const [k, inner] of Object.entries(v as object)) { const next = walk(inner, [...at, k], whole); if (next !== NOTHING) out.push([k, next]); }
      return out.length || whole ? Object.fromEntries(out) : NOTHING;
    }
    return whole ? v : NOTHING;
  };
  const value = walk(root, [], false);
  return { value: value === NOTHING ? null : value, empty: value === NOTHING, kept, of };
}
