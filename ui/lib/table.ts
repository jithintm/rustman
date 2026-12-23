// Turns a list inside a JSON response into rows and columns.
import { flatten, kindOf, label, passes, shape, textOf, values, type Rule, type Step } from "./pick";

export interface List { id: string; name: string; size: number }
export type Tone = "green" | "amber" | "rose" | "sky" | "violet" | "teal" | "orchid" | "plain";
export interface Column { id: string; name: string; number: boolean; width: number; /** The column people read first. */ main?: boolean; /** For a column of labels, such as a status: the color of each. */ tones?: Map<string, Tone> }
export type Row = Map<string, unknown>;
export interface Grid { columns: Column[]; rows: Row[] }
export interface Sort { column: string; down: boolean }
export interface TableView {
  list: string; hidden: string[]; rules: Rule[]; search: string; sort: Sort | null;
  /** Per column, the values that were unticked. */ off: Record<string, string[]>; /** Column ids that were moved, in order. */ order: string[]; widths: Record<string, number>; /** Keeps the first column in view. */ pin: boolean; compact: boolean;
}

/** Stands for a response without any list: its own fields, one per row. */
const FIELDS = "fields";
const MAX_COLUMNS = 300, MAX_DEPTH = 6;

/** Every list in the response, the longest top-level one first. A list inside a list is offered with its items joined. */
export function lists(value: unknown): List[] {
  const root = shape(value), out: (List & { depth: number })[] = [];
  for (const f of [root, ...flatten(root)]) {
    if (!f.kinds.has("list")) continue;
    const size = values(value, f.steps).length;
    if (size) out.push({ id: f.id, name: f.steps.length ? label(f.steps) : "All items", size, depth: f.steps.filter((s) => s === null).length });
  }
  out.sort((a, b) => a.depth - b.depth || b.size - a.size);
  if (!out.length && kindOf(value) === "object") return [{ id: FIELDS, name: "Fields", size: Object.keys(value as object).length }];
  return out.map(({ depth: _, ...l }) => l);
}
export const newView = (list: string): TableView => ({ list, hidden: [], rules: [], search: "", sort: null, off: {}, order: [], widths: {}, pin: true, compact: false });

const LABELS = /(^|[ _›-])(status|state|priority|severity|category|type|kind|role|level|plan|tier|gender|stage|availability\s*status)$/i, TITLES = /^(name|title|subject|full ?name|label|username|summary|headline)$/i;
const words = (list: string) => new RegExp(`^(${list})$`, "i");
const MEANING: [RegExp, Tone][] = [
  [words("urgent|critical|error|failed|failure|rejected|blocked|banned|cancell?ed|expired|overdue|out of stock|high risk|fatal|down|offline|deleted"), "rose"],
  [words("high|warning|warn|pending|waiting|on hold|low stock|in review|paused|unpaid|processing|degraded"), "amber"],
  [words("active|paid|success|succeeded|successful|done|complete|completed|in stock|approved|enabled|online|healthy|delivered|resolved|ok|up|yes|true|verified|published"), "green"],
  [words("open|new|in progress|running|medium|shipped|info|scheduled"), "sky"],
  [words("normal|low|none|inactive|disabled|draft|closed|archived|no|false|unknown|n/a"), "plain"],
];
const PALETTE: Tone[] = ["violet", "teal", "amber", "sky", "rose", "green", "orchid"];
/** Known words get the color people expect. The rest take turns, in name order, so a color stays with its label. */
function tones(labels: string[]): Map<string, Tone> {
  let next = 0;
  // Known words go first, most pressing at the front.
  const known = (l: string) => { const at = MEANING.findIndex(([test]) => test.test(l.trim().replace(/[_-]+/g, " "))); return at < 0 ? MEANING.length : at; };
  return new Map([...labels].sort((a, b) => known(a) - known(b) || a.localeCompare(b)).map((l) => [l, MEANING[known(l)]?.[1] ?? PALETTE[next++ % PALETTE.length]]));
}
const PEOPLE = /(^|[ _›-])(name|customer|user|author|owner|assignee|by|contact|person|city|country|address|email|phone|date|title)$/i;
/** Labels are short, repeat, and there are few of them. A telling name is enough in a short list. */
function labelled(name: string, found: unknown[]): Map<string, Tone> | undefined {
  if (!found.length || !found.every((v) => ["text", "boolean"].includes(kindOf(v)) && v !== "")) return;
  const different = [...new Set(found.map(show))];
  if (different.length > 12 || different.some((d) => d.length > 24)) return;
  return kindOf(found[0]) === "boolean" || LABELS.test(name) || (found.length >= 6 && !PEOPLE.test(name) && different.length <= found.length / 3) ? tones(different) : undefined;
}
/** The label column offered as one-click filters. */
export function quick(columns: Column[]): Column | undefined {
  const fit = columns.filter((c) => c.tones && c.tones.size > 1 && c.tones.size <= 8);
  return fit.find((c) => /status|priority|state|severity/i.test(c.name)) ?? fit.find((c) => LABELS.test(c.name)) ?? fit[0];
}
/** Clicking a label shows only that one; clicking more adds them; none left means all. */
export function pick(values: string[], off: string[], value: string): string[] {
  const on = off.length ? values.filter((v) => !off.includes(v)) : [], next = on.includes(value) ? on.filter((v) => v !== value) : [...on, value];
  return !next.length || next.length === values.length ? [] : values.filter((v) => !next.includes(v));
}

function read(item: unknown, keys: string[], row: Row, seen: Map<string, string[]>) {
  if (kindOf(item) === "object" && keys.length < MAX_DEPTH) {
    const entries = Object.entries(item as object);
    if (entries.length) { for (const [k, v] of entries) read(v, [...keys, k], row, seen); return; }
  }
  const id = JSON.stringify(keys);
  if (!seen.has(id)) { if (seen.size >= MAX_COLUMNS) return; seen.set(id, keys); }
  row.set(id, item);
}
export function grid(value: unknown, list: string): Grid {
  const items = list === FIELDS ? Object.entries(value as object).map(([Name, Value]) => ({ Name, Value })) : values(value, JSON.parse(list) as Step[]);
  const seen = new Map<string, string[]>();
  const rows = items.map((item) => { const row: Row = new Map(); if (list === FIELDS) { const f = item as { Name: string; Value: unknown }; for (const [k, v] of [["Name", f.Name], ["Value", f.Value]] as const) { const id = JSON.stringify([k]); seen.set(id, [k]); row.set(id, v); } } else read(item, [], row, seen); return row; });
  const all = [...seen];
  const columns = all.flatMap(([id, keys]): Column[] => {
    const cells = rows.flatMap((r) => (r.has(id) && r.get(id) !== null ? [r.get(id)] : []));
    // A group that is sometimes null needs no column of its own beside its fields.
    if (!cells.length && all.some(([, other]) => other.length > keys.length && keys.every((k, i) => k === other[i]))) return [];
    const name = keys.join(" › ") || "Value", longest = Math.max(name.length + 5, ...cells.slice(0, 200).map((c) => show(c).length));
    const labels = labelled(name, cells);
    return [{ id, name, tones: labels, number: cells.length > 0 && cells.every((c) => kindOf(c) === "number"), width: Math.round(Math.min(340, Math.max(76, longest * 8.2 + (labels ? 54 : 38)))) }];
  });
  const text = columns.filter((c) => !c.number && !c.tones && !/(^|› )_?(id|uuid|url|image|thumbnail)$/i.test(c.name)), main = text.find((c) => TITLES.test(c.name)) ?? text[0];
  if (main) main.main = true;
  return { columns, rows };
}

/** The text in a cell. Lists show their length; copying gives their JSON. */
export function show(v: unknown): string {
  if (v === undefined) return "";
  if (kindOf(v) === "list") { const n = (v as unknown[]).length, flat = (v as unknown[]).every((x) => !["list", "object"].includes(kindOf(x))); return flat && n && n < 9 ? (v as unknown[]).map(textOf).join(", ") : `${n} ${n === 1 ? "item" : "items"}`; }
  return textOf(v);
}
const blank = (v: unknown) => v === undefined || v === null || v === "";
function compare(a: unknown, b: unknown): number {
  if (kindOf(a) === "number" && kindOf(b) === "number") return Number(textOf(a)) - Number(textOf(b));
  return show(a).localeCompare(show(b), undefined, { numeric: true, sensitivity: "base" });
}
export const ordered = (columns: Column[], order: string[]) => (order.length ? [...columns].sort((a, b) => place(order, columns, a) - place(order, columns, b)) : columns);
const place = (order: string[], columns: Column[], c: Column) => { const at = order.indexOf(c.id); return at < 0 ? order.length + columns.indexOf(c) : at; };
/** The different values of a column among the rows the other filters leave, with how often each occurs. */
export function tally(all: Grid, view: TableView, id: string): { value: string; count: number }[] {
  const { [id]: _, ...off } = view.off, counts = new Map<string, number>();
  for (const row of arrange(all, { ...view, off, sort: null }).rows) { const v = show(row.get(id)); counts.set(v, (counts.get(v) ?? 0) + 1); }
  return [...counts].map(([value, count]) => ({ value, count })).sort((a, b) => a.value.localeCompare(b.value, undefined, { numeric: true, sensitivity: "base" }));
}
/** A block of cells; both ends count. */
export interface Range { top: number; bottom: number; left: number; right: number }
export function part({ columns, rows }: Grid, r: Range): Grid { return { columns: columns.slice(r.left, r.right + 1), rows: rows.slice(r.top, r.bottom + 1) }; }
export interface Totals { cells: number; numbers: number; sum: number; min: number; max: number }
export function total({ columns, rows }: Grid): Totals {
  const t: Totals = { cells: 0, numbers: 0, sum: 0, min: Infinity, max: -Infinity };
  for (const row of rows) for (const c of columns) {
    const v = row.get(c.id);
    if (blank(v)) continue;
    t.cells++;
    if (kindOf(v) !== "number") continue;
    const n = Number(textOf(v));
    t.numbers++; t.sum += n; t.min = Math.min(t.min, n); t.max = Math.max(t.max, n);
  }
  return t;
}
/** What the table shows: shown columns, and rows after search, conditions and sorting. */
export function arrange({ columns, rows }: Grid, view: TableView): Grid {
  const shown = ordered(columns, view.order).filter((c) => !view.hidden.includes(c.id)).map((c) => (view.widths[c.id] ? { ...c, width: view.widths[c.id] } : c)), find = view.search.trim().toLowerCase();
  const rules = view.rules.filter((r) => columns.some((c) => c.id === r.field) && (r.op === "exists" || r.value.trim() !== ""));
  const off = Object.entries(view.off).filter(([id, values]) => values.length && columns.some((c) => c.id === id)).map(([id, values]) => [id, new Set(values)] as const);
  let out = rows.filter((row) => off.every(([id, values]) => !values.has(show(row.get(id)))) && rules.every((r) => passes(row.has(r.field) ? [row.get(r.field)] : [], r)) && (!find || shown.some((c) => show(row.get(c.id)).toLowerCase().includes(find))));
  const { sort } = view;
  if (sort) out = [...out].sort((x, y) => {
    const a = x.get(sort.column), b = y.get(sort.column);
    return blank(a) || blank(b) ? Number(blank(a)) - Number(blank(b)) : compare(a, b) * (sort.down ? -1 : 1);
  });
  return { columns: shown, rows: out };
}

export type Format = "sheet" | "csv" | "markdown" | "json";
const full = (v: unknown) => (blank(v) ? "" : textOf(v));
/** The server chose this text. A spreadsheet must not run it as a formula. */
const safe = (v: unknown) => { const t = full(v); return kindOf(v) !== "number" && /^\s*[=@]|^\s*[+-](?![\d\s().-]*$)/.test(t) ? `'${t}` : t; };
/** For the Excel writer. Lists go in as their JSON. */
export const workbook = (name: string, { columns, rows }: Grid) => ({ name, columns: columns.map((c) => ({ name: c.name, width: c.width })), rows: rows.map((r) => columns.map((c) => { const v = r.get(c.id); return ["list", "object"].includes(kindOf(v)) ? textOf(v) : v ?? null; })) });
/** Cells without their headings, as a spreadsheet copies them. */
export const cells = (grid: Grid) => (grid.rows.length === 1 && grid.columns.length === 1 ? full(grid.rows[0].get(grid.columns[0].id)) : write(grid, "sheet", false));
export function write({ columns, rows }: Grid, format: Format, heading = true): string {
  if (format === "json") return JSON.stringify(rows.map((r) => Object.fromEntries(columns.filter((c) => r.has(c.id)).map((c) => [c.name, r.get(c.id)]))), null, 2);
  if (format === "markdown") {
    const line = (cells: string[]) => `| ${cells.map((c) => c.replace(/\\/g, "\\\\").replace(/\|/g, "\\|").replace(/\s*[\r\n]+\s*/g, " ")).join(" | ")} |`;
    return [line(columns.map((c) => c.name)), `| ${columns.map((c) => (c.number ? "---:" : "---")).join(" | ")} |`, ...rows.map((r) => line(columns.map((c) => full(r.get(c.id)))))].join("\n");
  }
  const by = format === "csv" ? "," : "\t", quote = (t: string) => (/["\r\n\t,]/.test(t) && (format === "csv" || /["\r\n\t]/.test(t)) ? `"${t.replace(/"/g, '""')}"` : t);
  return [...(heading ? [columns.map((c) => quote(safe(c.name)))] : []), ...rows.map((r) => columns.map((c) => quote(safe(r.get(c.id)))))].map((cells) => cells.join(by)).join(format === "csv" ? "\r\n" : "\n");
}
