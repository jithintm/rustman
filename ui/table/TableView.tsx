import { useDeferredValue, useEffect, useMemo, useRef, useState, type ClipboardEvent, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { Add01Icon, ArrowDown01Icon, ArrowUp01Icon, Cancel01Icon, Copy01Icon, Download01Icon, LayoutTwoColumnIcon, Search01Icon, Tick02Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/arc/popover/popover";
import { OPS } from "@/response/FilterPanel";
import { copy, Empty } from "@/response/common";
import { parse } from "@/response/parse";
import { uid } from "@/lib/make";
import type { RuleOp } from "@/lib/pick";
import { textOf, kindOf } from "@/lib/pick";
import { arrange, cells, grid, lists, newView, ordered, part, pick, quick, show, tally, total, workbook, write, type Column, type Format, type Range, type TableView as View } from "@/lib/table";
import { api, pickSavePath } from "@/api";
import { closeTable, notify, patchTable, useStore, type Table } from "@/store";
import { ColumnMenu } from "./ColumnMenu";
import s from "./TableView.module.css";

const SPARE = 12;
/** Rows that start with their own id need no row number beside it. */
const ID = /^_?id$/i, edgeOf = (columns: Column[]) => (columns[0] && ID.test(columns[0].name) ? 0 : 52);
interface Spot { row: number; col: number }
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 6 });
const span = (a: Spot, b: Spot): Range => ({ top: Math.min(a.row, b.row), bottom: Math.max(a.row, b.row), left: Math.min(a.col, b.col), right: Math.max(a.col, b.col) });
/** Marks what the search found. */
function Marked({ text, find }: { text: string; find: string }) {
  if (!find) return text;
  const out = [], low = text.toLowerCase();
  let at = 0;
  // A letter that changes length in lower case would shift every mark after it.
  if (low.length !== text.length) return text;
  for (let hit = low.indexOf(find); hit >= 0; hit = low.indexOf(find, at)) { out.push(text.slice(at, hit), <mark key={hit}>{text.slice(hit, hit + find.length)}</mark>); at = hit + find.length; }
  return <>{out}{text.slice(at)}</>;
}
/** A nested name with its path dimmed, so the field itself is what you read. */
function Name({ text }: { text: string }) {
  const at = text.lastIndexOf(" › ") + 1;
  return at ? <><i>{text.slice(0, at + 2)}</i>{text.slice(at + 2)}</> : text;
}
function Cell({ column, cell, text, find }: { column: Column; cell: unknown; text: string; find: string }) {
  if (cell == null) return text;
  if (typeof cell === "boolean") return <span className={s.dot} data-tone={cell ? "green" : "plain"}><Marked text={text} find={find} /></span>;
  if (column.tones) return <span className={s.tag} data-tone={column.tones.get(text) ?? "plain"}><Marked text={text} find={find} /></span>;
  if (Array.isArray(cell) && cell.length && cell.every((v) => typeof v === "string" && v && v.length <= 24)) return <span className={s.bits}>{cell.slice(0, 3).map((v, i) => <span key={i}><Marked text={v} find={find} /></span>)}{cell.length > 3 && <small>+{cell.length - 3}</small>}</span>;
  return <Marked text={text.slice(0, 400)} find={find} />;
}
const pretty = (v: unknown) => (["list", "object"].includes(kindOf(v)) ? JSON.stringify(v, null, 2) : v == null ? String(v ?? "") : textOf(v));
const COPY: [Format, string, string][] = [["sheet", "For a spreadsheet", "Paste into Excel, Numbers or Google Sheets"], ["csv", "CSV", "Text with commas"], ["markdown", "Markdown", "For GitHub, Notion or chat"], ["json", "JSON", "A list of the rows shown"]];

export function TableView({ table }: { table: Table }) {
  const { value, view } = table, ROW = view.compact ? 32 : 44;
  const change = (patch: Partial<View>) => patchTable(table.id, { view: { ...view, ...patch } });
  const newer = useStore((st) => { const run = st.runs[table.tabId]; return run?.http && run.id !== table.runId ? run : null; });
  const choices = useMemo(() => lists(value), [value]);
  const all = useMemo(() => grid(value, view.list), [value, view.list]);
  const late = useDeferredValue(view), [room, setRoom] = useState(0), [moved, setMoved] = useState(false);
  const shown = useMemo(() => {
    const out = arrange(all, late.list === view.list ? late : view), spare = room - edgeOf(out.columns) - out.columns.reduce((n, c) => n + c.width, 0), wide = out.columns.find((c) => c.main) ?? out.columns.at(-1);
    // The main column takes spare room first and the others share the rest, so the table always fills its card.
    const free = out.columns.filter((c) => !view.widths[c.id]), extra = wide && !view.widths[wide.id] ? Math.min(spare, 200) : 0;
    return spare > 0 && free.length ? { ...out, columns: out.columns.map((c) => (free.includes(c) ? { ...c, width: c.width + (c === wide ? extra : 0) + Math.floor((spare - extra) / free.length) } : c)) } : out;
  }, [all, late, view, room]);
  const box = useRef<HTMLDivElement>(null), [top, setTop] = useState(0), [height, setHeight] = useState(800);
  const [find, setFind] = useState(""), [sheetApp, setSheetApp] = useState<string | null>(null);
  const [from1, setAnchor] = useState<Spot | null>(null), [to1, setEnd] = useState<Spot | null>(null), picking = useRef(false);
  useEffect(() => { api.sheetApp().then(setSheetApp, () => {}); }, []);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const watch = new ResizeObserver(() => { setHeight(el.clientHeight); setRoom(el.clientWidth); });
    watch.observe(el);
    // Without a text selection WebKit greys out Copy unless this event is taken.
    const allow = (e: Event) => e.preventDefault();
    el.addEventListener("beforecopy", allow);
    return () => { watch.disconnect(); el.removeEventListener("beforecopy", allow); };
  }, []);
  // A shorter result must not leave the view scrolled past its end.
  useEffect(() => { box.current?.scrollTo({ top: 0 }); setTop(0); }, [view.search, view.rules, view.sort, view.list, view.off]);
  useEffect(() => { setAnchor(null); setEnd(null); }, [shown]);

  const EDGE = edgeOf(shown.columns);
  const from = Math.max(0, Math.floor(top / ROW) - SPARE), to = Math.min(shown.rows.length, Math.ceil((top + height) / ROW) + SPARE);
  const setRule = (id: string, patch: object) => change({ rules: view.rules.map((r) => (r.id === id ? { ...r, ...patch } : r)) });
  const toggle = (id: string) => change({ hidden: view.hidden.includes(id) ? view.hidden.filter((x) => x !== id) : [...view.hidden, id] });
  const sortBy = (id: string) => change({ sort: view.sort?.column !== id ? { column: id, down: false } : view.sort.down ? null : { column: id, down: true } });
  const refresh = () => {
    const json = newer?.http && parse(newer.http);
    if (!json) return;
    const next = lists(json.value);
    if (next.length) patchTable(table.id, { value: json.value, runId: newer!.id, view: next.some((l) => l.id === view.list) ? view : newView(next[0].id) });
  };
  const last: Spot = { row: shown.rows.length - 1, col: shown.columns.length - 1 };
  const range = from1 && to1 && last.row >= 0 && last.col >= 0 ? span(from1, to1) : null;
  const block = useMemo(() => (range ? part(shown, range) : null), [shown, range?.top, range?.bottom, range?.left, range?.right]);
  const sums = useMemo(() => (block ? total(block) : null), [block]);
  const one = block && block.rows.length === 1 && block.columns.length === 1 ? { column: block.columns[0], value: block.rows[0].get(block.columns[0].id) } : null;
  const spot = (e: PointerEvent): Spot | null => { const td = (e.target as Element).closest<HTMLElement>("td[data-c]"); return td ? { row: Number(td.dataset.r), col: Number(td.dataset.c) } : null; };
  const reach = (p: Spot) => {
    const el = box.current!, x = shown.columns.slice(0, p.col).reduce((n, c) => n + c.width, EDGE), w = shown.columns[p.col].width, y = p.row * ROW, side = EDGE + (view.pin && p.col > 0 ? shown.columns[0].width : 0);
    if (y < el.scrollTop) el.scrollTop = y; else if (y + ROW * 2 > el.scrollTop + el.clientHeight) el.scrollTop = y + ROW * 2 - el.clientHeight;
    if (x - side < el.scrollLeft) el.scrollLeft = x - side; else if (x + w > el.scrollLeft + el.clientWidth) el.scrollLeft = x + w - el.clientWidth;
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.target !== box.current || last.row < 0 || last.col < 0) return;
    const by = ({ ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1], PageUp: [-Math.floor(height / ROW), 0], PageDown: [Math.floor(height / ROW), 0] } as Record<string, number[]>)[e.key];
    if (by) {
      e.preventDefault();
      const far = e.metaKey ? 1e9 : 1, now = to1 ?? { row: 0, col: 0 }, fit = (n: number, max: number) => Math.min(max, Math.max(0, n));
      const next = to1 ? { row: fit(now.row + by[0] * far, last.row), col: fit(now.col + by[1] * far, last.col) } : now;
      if (!e.shiftKey || !from1) setAnchor(next);
      setEnd(next); reach(next);
    } else if (e.metaKey && e.key === "a") { e.preventDefault(); setAnchor({ row: 0, col: 0 }); setEnd(last); }
    else if (e.metaKey && e.key === "c" && block) { e.preventDefault(); void copy(cells(block), said(block.rows.length * block.columns.length)); }
    else if (e.key === "Escape") { setAnchor(null); setEnd(null); }
  };
  const said = (n: number) => `Copied ${n} ${n === 1 ? "cell" : "cells"}`;
  // The Copy menu item arrives as an event instead of a key.
  const onCopy = (e: ClipboardEvent) => { if (!block) return; e.preventDefault(); e.clipboardData.setData("text/plain", cells(block)); notify(said(block.rows.length * block.columns.length)); };
  const save = async (kind: "xlsx" | "csv") => {
    try {
      const path = await pickSavePath(`${table.name.replace(/ › /g, " ").replace(/[/\\:*?"<>|\x00-\x1f]/g, "_").replace(/^[.\s]+/, "") || "table"}.${kind}`);
      if (!path) return;
      const cut = await api.saveTable(path, kind === "csv" ? { csv: write(shown, "csv") } : { sheet: workbook(table.name, shown) });
      const open = () => void api.openSaved(path).catch((e) => notify("Could not open the file", String(e)));
      notify(`Saved ${shown.rows.length} ${shown.rows.length === 1 ? "row" : "rows"}`, cut ? `${path}. ${cut} very long ${cut === 1 ? "cell was" : "cells were"} shortened to fit Excel.` : path, undefined, { label: sheetApp ? `Open in ${sheetApp}` : "Open", run: open });
    } catch (e) { notify("Could not save the table", String(e)); }
  };
  const resize = (e: PointerEvent<HTMLElement>, id: string, was: number) => {
    e.preventDefault(); e.stopPropagation();
    const el = e.currentTarget, x = e.clientX; el.setPointerCapture(e.pointerId);
    el.onpointermove = (m) => change({ widths: { ...view.widths, [id]: Math.round(Math.min(900, Math.max(56, was + m.clientX - x))) } });
    el.onpointerup = el.onpointercancel = () => { el.onpointermove = null; };
  };
  const cuts = Object.entries(view.off).filter(([id, v]) => v.length && all.columns.some((c) => c.id === id));
  const label = useMemo(() => quick(ordered(all.columns, view.order).filter((c) => !view.hidden.includes(c.id))), [all, view.order, view.hidden]);
  const counts = useMemo(() => (label ? new Map(tally(all, late, label.id).map((v) => [v.value, v.count])) : null), [all, late, label]);
  const labels = label ? [...label.tones!.keys()] : [], gone = label ? view.off[label.id] ?? [] : [], needle = late.search.trim().toLowerCase();
  const others = cuts.filter(([id]) => id !== label?.id), narrowed = !!view.search || view.rules.length > 0 || cuts.length > 0;
  const usable = useMemo(() => { const json = newer?.http && !newer.http.isBinary ? parse(newer.http) : null; return !!json && lists(json.value).length > 0; }, [newer]);
  const width = EDGE + shown.columns.reduce((n, c) => n + c.width, 0), visible = all.columns.length - view.hidden.filter((h) => all.columns.some((c) => c.id === h)).length;
  const listed = choices.find((l) => l.id === view.list);
  const filtered = shown.rows.length !== all.rows.length;

  return (
    <div className={s.root}>
      <header className={s.top} data-tauri-drag-region>
        {choices.length > 1 ? <Popover>
          <PopoverTrigger asChild><button type="button" className={s.pick} aria-label="List to show"><strong className={s.title}>{listed?.name ?? table.name}</strong><Icon icon={ArrowDown01Icon} size={16} /></button></PopoverTrigger>
          <PopoverContent align="start" className={s.menu} aria-label="Lists in this response"><div className={s.lists}>{choices.map((l) => <button key={l.id} type="button" className={s.choice} aria-current={l.id === view.list || undefined} onClick={() => change(newView(l.id))}><span>{l.name}</span><small>{l.size}</small></button>)}</div></PopoverContent>
        </Popover> : <strong className={s.title} data-tauri-drag-region>{table.name}</strong>}
        <span className={s.muted} role="status">{filtered ? `${shown.rows.length} of ${all.rows.length} rows` : `${all.rows.length} ${all.rows.length === 1 ? "row" : "rows"}`}</span>
        {usable && <Button size="sm" variant="secondary" onClick={refresh}>Show the newer response</Button>}
        <span className={s.space} data-tauri-drag-region />
        <Popover>
          <PopoverTrigger asChild><Button size="sm" variant="ghost"><Icon icon={LayoutTwoColumnIcon} size={14} />Columns {visible < all.columns.length ? `${visible} of ${all.columns.length}` : all.columns.length}</Button></PopoverTrigger>
          <PopoverContent align="end" className={s.menu} aria-label="Columns">
            {all.columns.length > 8 && <input className={s.input} type="text" value={find} placeholder="Find a column" aria-label="Find a column" onChange={(e) => setFind(e.target.value)} />}
            <div className={s.both}><button type="button" className={s.text} onClick={() => change({ hidden: [] })}>Show all</button><button type="button" className={s.text} onClick={() => change({ hidden: all.columns.map((c) => c.id) })}>Hide all</button></div>
            <div className={s.checks}>{ordered(all.columns, view.order).filter((c) => c.name.toLowerCase().includes(find.trim().toLowerCase())).map((c) => <label key={c.id}><input type="checkbox" checked={!view.hidden.includes(c.id)} onChange={() => toggle(c.id)} /><span>{c.name}</span></label>)}</div>
            <hr /><div className={s.checks}><label><input type="checkbox" checked={view.pin} onChange={(e) => change({ pin: e.target.checked })} /><span>Keep the first column in view</span></label><label><input type="checkbox" checked={view.compact} onChange={(e) => change({ compact: e.target.checked })} /><span>Smaller rows</span></label></div>
          </PopoverContent>
        </Popover>
        <Popover>
          <PopoverTrigger asChild><Button size="sm" variant="ghost" disabled={!shown.rows.length || !shown.columns.length}><Icon icon={Copy01Icon} size={14} />Copy</Button></PopoverTrigger>
          <PopoverContent align="end" className={s.menu} aria-label="Copy table">
            {COPY.map(([format, name, note]) => <button key={format} type="button" className={s.choice} onClick={() => void copy(write(shown, format), `Copied ${shown.rows.length} ${shown.rows.length === 1 ? "row" : "rows"}`)}><span>{name}</span><small>{note}</small></button>)}
          </PopoverContent>
        </Popover>
        <Popover>
          <PopoverTrigger asChild><Button size="sm" disabled={!shown.columns.length}><Icon icon={Download01Icon} size={14} />Save</Button></PopoverTrigger>
          <PopoverContent align="end" className={s.menu} aria-label="Save table">
            <button type="button" className={s.choice} onClick={() => void save("xlsx")}><span>Excel (.xlsx)</span><small>Headings, filters and real numbers</small></button>
            <button type="button" className={s.choice} onClick={() => void save("csv")}><span>CSV (.csv)</span><small>Plain values for any app</small></button>
          </PopoverContent>
        </Popover>
        <Button size="sm" variant="ghost" iconOnly aria-label="Close table" title="Close table (⌘W)" onClick={() => closeTable(table.id)}><Icon icon={Cancel01Icon} /></Button>
      </header>
      <div className={s.tools}>
        <span className={s.find}><Icon icon={Search01Icon} size={16} /><input className={`${s.input} ${s.search}`} type="text" value={view.search} placeholder="Search the table" aria-label="Search the table" spellCheck={false} onChange={(e) => change({ search: e.target.value })} onKeyDown={(e) => e.key === "Escape" && change({ search: "" })} /></span>
        {all.columns.length > 0 && <Button size="sm" variant="ghost" onClick={() => change({ rules: [...view.rules, { id: uid(), field: all.columns[0].id, op: all.columns[0].number ? "is" : "contains", value: "" }] })}><Icon icon={Add01Icon} size={14} />Filter</Button>}
        {label && labels.map((l) => { const on = gone.length > 0 && !gone.includes(l); return <button key={l} type="button" className={s.pill} aria-pressed={on} title={`${label.name}: ${l}`} onClick={() => change({ off: { ...view.off, [label.id]: pick(labels, gone, l) } })}>{on && <Icon icon={Tick02Icon} size={14} />}{l}<small>{counts?.get(l) ?? 0}</small></button>; })}
        {narrowed && <button type="button" className={s.reset} onClick={() => change({ search: "", rules: [], off: {} })}>Clear filters</button>}
      </div>
      {others.length > 0 && <div className={s.chips} role="group" aria-label="Column filters">
        {others.map(([id, v]) => { const name = all.columns.find((c) => c.id === id)!.name; return <span key={id} className={s.chip}>{name}: {v.length} hidden<button type="button" aria-label={`Clear the ${name} filter`} onClick={() => change({ off: { ...view.off, [id]: [] } })}><Icon icon={Cancel01Icon} size={14} /></button></span>; })}
      </div>}
      {view.rules.length > 0 && <div className={s.rules} role="group" aria-label="Filters">
        {view.rules.map((r, i) => {
          const sample = all.rows.find((row) => row.get(r.field) != null)?.get(r.field);
          return (
            <div key={r.id} className={s.rule}>
              <span className={s.muted}>{i ? "and" : "Only where"}</span>
              <select className={s.input} aria-label="Column" value={r.field} onChange={(e) => setRule(r.id, { field: e.target.value })}>{!all.columns.some((c) => c.id === r.field) && <option value={r.field}>Column not in this list</option>}{all.columns.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}</select>
              <select className={s.input} aria-label="Comparison" value={r.op} onChange={(e) => setRule(r.id, { op: e.target.value as RuleOp })}>{OPS.map(([op, text]) => <option key={op} value={op}>{text}</option>)}</select>
              {r.op !== "exists" && <input className={s.input} aria-label="Value" autoFocus={!r.value} value={r.value} placeholder={show(sample).slice(0, 40) || "Value"} spellCheck={false} onChange={(e) => setRule(r.id, { value: e.target.value })} />}
              <button type="button" className={s.x} aria-label="Remove filter" onClick={() => change({ rules: view.rules.filter((x) => x.id !== r.id) })}><Icon icon={Cancel01Icon} size={14} /></button>
            </div>
          );
        })}
      </div>}
      <div className={s.card}>
      <div ref={box} className={s.scroll} data-moved={moved || undefined} tabIndex={0} role="region" aria-label={`Table of ${table.name}`} onScroll={(e) => { setTop(e.currentTarget.scrollTop); setMoved(e.currentTarget.scrollLeft > 0); }} onKeyDown={onKey} onCopy={onCopy}
        onPointerDown={(e) => { const p = spot(e); if (!p || e.button) return; e.preventDefault(); box.current!.focus({ preventScroll: true }); picking.current = true; if (!e.shiftKey || !from1) setAnchor(p); setEnd(p); }}
        onPointerOver={(e) => { if (!picking.current) return; if (!e.buttons) { picking.current = false; return; } const p = spot(e); if (p) setEnd(p); }} onPointerUp={() => { picking.current = false; }}>
        {!shown.columns.length ? <Empty title="No columns shown"><Button size="sm" variant="secondary" onClick={() => change({ hidden: [] })}>Show all columns</Button></Empty>
          : !shown.rows.length ? <Empty title="No rows match"><Button size="sm" variant="secondary" onClick={() => change({ search: "", rules: [], off: {} })}>Clear search and filters</Button></Empty>
          : <table style={{ width, "--row": `${ROW}px`, "--edge": `${EDGE}px` } as CSSProperties} aria-rowcount={shown.rows.length + 1}>
            <colgroup>{EDGE > 0 && <col style={{ width: EDGE }} />}{shown.columns.map((c) => <col key={c.id} style={{ width: c.width }} />)}</colgroup>
            <thead><tr>{EDGE > 0 && <th className={s.at} scope="col"><span className="sr-only">Row</span></th>}
              {shown.columns.map((c, at) => {
                const sort = view.sort?.column === c.id ? view.sort : null;
                return <th key={c.id} scope="col" data-sorted={!!sort || undefined} className={view.pin && at === 0 ? s.pin : undefined} data-number={(c.number && (at > 0 || EDGE > 0)) || undefined} aria-sort={sort ? (sort.down ? "descending" : "ascending") : undefined}>
                  <div><button type="button" className={s.sort} title={`Sort by ${c.name}`} onClick={() => sortBy(c.id)}><span><Name text={c.name} /></span>{sort && <Icon icon={sort.down ? ArrowDown01Icon : ArrowUp01Icon} size={14} />}</button>
                    <ColumnMenu column={c} all={all} view={view} shown={shown.columns} change={change} /></div>
                  <span className={s.edge} title="Drag to resize, double-click to fit" onPointerDown={(e) => resize(e, c.id, c.width)} onDoubleClick={() => { const { [c.id]: _, ...widths } = view.widths; change({ widths }); }} />
                </th>;
              })}</tr></thead>
            <tbody>
              {from > 0 && <tr aria-hidden="true"><td colSpan={shown.columns.length + (EDGE ? 1 : 0)} style={{ height: from * ROW, padding: 0, border: 0 }} /></tr>}
              {shown.rows.slice(from, to).map((row, i) => (
                <tr key={from + i} aria-rowindex={from + i + 2}>{EDGE > 0 && <td className={s.at}>{from + i + 1}</td>}
                  {shown.columns.map((c, at) => { const cell = row.get(c.id), text = show(cell), r = from + i, on = range && r >= range.top && r <= range.bottom && at >= range.left && at <= range.right; return <td key={c.id} data-r={r} data-c={at} data-on={on || undefined} data-sorted={view.sort?.column === c.id || undefined} data-t={(on && r === range.top) || undefined} data-b={(on && r === range.bottom) || undefined} data-l={(on && at === range.left) || undefined} data-r2={(on && at === range.right) || undefined} data-end={(to1?.row === r && to1.col === at) || undefined} className={view.pin && at === 0 ? s.pin : undefined} data-number={(c.number && (at > 0 || EDGE > 0)) || undefined} data-id={(!EDGE && at === 0) || undefined} data-main={c.main || undefined} data-none={cell === null || undefined} title={text.length > 24 ? text.slice(0, 1000) : undefined}><Cell column={c} cell={cell} text={text} find={needle} /></td>; })}
                </tr>
              ))}
              {to < shown.rows.length && <tr aria-hidden="true"><td colSpan={shown.columns.length + (EDGE ? 1 : 0)} style={{ height: (shown.rows.length - to) * ROW, padding: 0, border: 0 }} /></tr>}
            </tbody>
          </table>}
      </div>
      {one && <div className={s.detail}><strong>{one.column.name}</strong><pre className="selectable" data-code={typeof one.value === "object" || undefined}>{pretty(one.value).slice(0, 20000) || " "}</pre></div>}
      <footer className={s.foot} role="status">
        {sums && block && !one ? <>
          <span>{block.rows.length} × {block.columns.length} selected</span><span>Count <b>{number.format(sums.cells)}</b></span>
          {sums.numbers > 0 && <><span>Sum <b>{number.format(sums.sum)}</b></span><span>Average <b>{number.format(sums.sum / sums.numbers)}</b></span><span>Lowest <b>{number.format(sums.min)}</b></span><span>Highest <b>{number.format(sums.max)}</b></span></>}
        </> : <span>{one ? "Drag to select more cells. ⌘C copies." : "Click a cell to see all of it. Drag to select and total."}</span>}
      </footer>
      </div>
    </div>
  );
}
