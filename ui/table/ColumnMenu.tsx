import { useMemo, useState } from "react";
import { ArrowDown01Icon, FilterHorizontalIcon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/arc/popover/popover";
import { tally, type Column, type Grid, type TableView as View } from "@/lib/table";
import s from "./TableView.module.css";

const SHOWN = 300;

function Menu({ column, all, view, shown, change, close }: { column: Column; all: Grid; view: View; shown: Column[]; change: (patch: Partial<View>) => void; close: () => void }) {
  const [find, setFind] = useState("");
  const values = useMemo(() => tally(all, view, column.id), [all, view, column.id]);
  const off = new Set(view.off[column.id]), needle = find.trim().toLowerCase(), found = values.filter((v) => (v.value || "(empty)").toLowerCase().includes(needle));
  const set = (list: string[], on: boolean) => { const next = new Set(off); for (const v of list) if (on) next.delete(v); else next.add(v); change({ off: { ...view.off, [column.id]: [...next] } }); };
  const only = (value: string) => change({ off: { ...view.off, [column.id]: values.filter((v) => v.value !== value).map((v) => v.value) } });
  const at = shown.findIndex((c) => c.id === column.id);
  const move = (by: number) => { const order = shown.map((c) => c.id); [order[at], order[at + by]] = [order[at + by], order[at]]; change({ order }); };
  const act = (run: () => void) => () => { run(); close(); };
  const on = found.filter((v) => !off.has(v.value)).length;
  return (
    <>
      <button type="button" className={s.choice} onClick={act(() => change({ sort: { column: column.id, down: false } }))}>{column.number ? "Sort smallest first" : "Sort A to Z"}</button>
      <button type="button" className={s.choice} onClick={act(() => change({ sort: { column: column.id, down: true } }))}>{column.number ? "Sort largest first" : "Sort Z to A"}</button>
      <div className={s.pair}>
        <button type="button" className={s.choice} disabled={at < 1} onClick={() => move(-1)}>Move left</button>
        <button type="button" className={s.choice} disabled={at === shown.length - 1} onClick={() => move(1)}>Move right</button>
        <button type="button" className={s.choice} onClick={act(() => change({ hidden: [...view.hidden, column.id] }))}>Hide</button>
      </div>
      <hr />
      <input className={s.input} type="text" value={find} placeholder={`Find in ${values.length} ${values.length === 1 ? "value" : "values"}`} aria-label="Find a value" spellCheck={false} onChange={(e) => setFind(e.target.value)} />
      <div className={s.checks}>
        <label><input type="checkbox" checked={found.length > 0 && on === found.length} ref={(el) => { if (el) el.indeterminate = on > 0 && on < found.length; }} onChange={(e) => set(found.map((v) => v.value), e.target.checked)} /><span>{needle ? "All found" : "All"}</span></label>
        {found.slice(0, SHOWN).map((v) => (
          <label key={v.value} className={s.value}><input type="checkbox" checked={!off.has(v.value)} onChange={(e) => set([v.value], e.target.checked)} /><span title={v.value}>{v.value || "(empty)"}</span><small>{v.count}</small>
            <button type="button" className={s.text} onClick={(e) => { e.preventDefault(); only(v.value); }}>Only</button></label>
        ))}
        {found.length > SHOWN && <p className={s.muted}>{found.length - SHOWN} more. Type to find them.</p>}
      </div>
    </>
  );
}
export function ColumnMenu(props: { column: Column; all: Grid; view: View; shown: Column[]; change: (patch: Partial<View>) => void }) {
  const [open, setOpen] = useState(false), filtered = !!props.view.off[props.column.id]?.length;
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild><button type="button" className={s.more} data-on={filtered || undefined} aria-label={`${props.column.name} options${filtered ? ", filtered" : ""}`}><Icon icon={filtered ? FilterHorizontalIcon : ArrowDown01Icon} size={14} /></button></PopoverTrigger>
      <PopoverContent align="end" className={s.menu} aria-label={`${props.column.name} options`}>{open && <Menu {...props} close={() => setOpen(false)} />}</PopoverContent>
    </Popover>
  );
}
