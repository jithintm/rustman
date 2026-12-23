import { useMemo, useState } from "react";
import { Add01Icon, ArrowRight01Icon, Cancel01Icon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import { uid } from "@/lib/make";
import { flatten, label, listOf, rows, tick, toggle, type Field, type Picked, type RuleOp } from "@/lib/pick";
import f from "./FilterPanel.module.css";

export const OPS: [RuleOp, string][] = [["is", "is"], ["isNot", "is not"], ["contains", "contains"], ["more", "is more than"], ["less", "is less than"], ["exists", "has a value"]];
const leaf = (x: Field) => !rows(x).length;
const note = (x: Field) => (x.kinds.has("list") ? `list of ${x.size}` : !leaf(x) ? "group" : x.sample || [...x.kinds].join(" or "));

function Row({ field, root, picked, open, onOpen, onPick, level, found }: { field: Field; root: Field; picked: string[]; open: Set<string>; onOpen: (id: string) => void; onPick: (fields: string[]) => void; level: number; found: Set<string> | null }) {
  const state = tick(field, picked), inner = rows(field).filter((c) => !found || found.has(c.id)), shown = found ? inner.length > 0 : open.has(field.id);
  return (
    <li>
      <div className={f.field} style={{ paddingLeft: level * 18 }}>
        {inner.length ? <button type="button" className={f.twist} data-open={shown} aria-expanded={shown} aria-label={`${shown ? "Close" : "Open"} ${field.name}`} onClick={() => onOpen(field.id)}><Icon icon={ArrowRight01Icon} size={14} /></button> : <span className={f.twist} />}
        <label>
          <input type="checkbox" checked={state === "on"} ref={(el) => { if (el) el.indeterminate = state === "some"; }} onChange={() => onPick(toggle(root, field, picked))} />
          <span className={f.name}>{field.name || '""'}</span>
          <span className={f.note}>{note(field)}</span>
        </label>
      </div>
      {shown && inner.length > 0 && <ul>{inner.map((c) => <Row key={c.id} {...{ field: c, root, picked, open, onOpen, onPick, found }} level={level + 1} />)}</ul>}
    </li>
  );
}

/** Tick the fields to keep; add conditions to keep only some items of a list. */
export function FilterPanel({ root, value, onChange }: { root: Field; value: Picked; onChange: (value: Picked) => void }) {
  const all = useMemo(() => flatten(root), [root]);
  // Lists open by themselves: their fields are what people look for.
  const [open, setOpen] = useState(() => new Set(all.filter((x) => x.steps.length === 1 && x.kinds.has("list")).map((x) => x.id)));
  const [search, setSearch] = useState("");
  const found = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return null;
    const out = new Set<string>();
    const walk = (x: Field, inside: boolean): boolean => {
      const hit = inside || x.name.toLowerCase().includes(q), deeper = rows(x).map((c) => walk(c, hit)).some(Boolean);
      if (hit || deeper) out.add(x.id);
      return hit || deeper;
    };
    rows(root).forEach((x) => walk(x, false));
    return out;
  }, [root, search]);
  // A condition thins out a list, so only fields inside one qualify.
  const testable = useMemo(() => all.filter((x) => listOf(x.steps) && (leaf(x) || x.kinds.has("list"))), [all]);
  const setRule = (id: string, patch: object) => onChange({ ...value, rules: value.rules.map((r) => (r.id === id ? { ...r, ...patch } : r)) });
  const top = rows(root).filter((x) => !found || found.has(x.id));
  if (!rows(root).length) return <div className={f.panel}><p className={f.hint}>This response has no fields to choose from.</p></div>;
  return (
    <div className={f.panel} role="group" aria-label="Filter response">
      <div className={f.head}>
        <strong>Show these fields</strong>
        <input className={f.input} type="text" value={search} onChange={(e) => setSearch(e.target.value)} placeholder="Find a field" aria-label="Find a field" spellCheck={false} />
      </div>
      <ul className={f.tree}>
        {top.map((x) => <Row key={x.id} field={x} root={root} picked={value.fields} open={open} level={0} found={found} onPick={(fields) => onChange({ ...value, fields })}
          onOpen={(id) => setOpen((o) => { const n = new Set(o); if (!n.delete(id)) n.add(id); return n; })} />)}
        {!top.length && <li className={f.hint}>No field has that name.</li>}
      </ul>
      {testable.length > 0 && (
        <div className={f.rules}>
          {value.rules.map((r, i) => (
            <div key={r.id} className={f.rule}>
              <span className={f.word}>{i ? "and" : "Only where"}</span>
              <select className={f.input} aria-label="Field" value={r.field} onChange={(e) => setRule(r.id, { field: e.target.value })}>
                {!testable.some((x) => x.id === r.field) && <option value={r.field}>Field not in this response</option>}
                {testable.map((x) => <option key={x.id} value={x.id}>{label(x.steps)}</option>)}
              </select>
              <select className={f.input} aria-label="Comparison" value={r.op} onChange={(e) => setRule(r.id, { op: e.target.value })}>{OPS.map(([op, text]) => <option key={op} value={op}>{text}</option>)}</select>
              {r.op !== "exists" && <input className={f.input} aria-label="Value" autoFocus={!r.value} value={r.value} spellCheck={false} onChange={(e) => setRule(r.id, { value: e.target.value })}
                placeholder={testable.find((x) => x.id === r.field)?.sample || "Value"} />}
              <button type="button" className={f.remove} aria-label="Remove condition" onClick={() => onChange({ ...value, rules: value.rules.filter((x) => x.id !== r.id) })}><Icon icon={Cancel01Icon} size={14} /></button>
            </div>
          ))}
          <button type="button" className={f.add} onClick={() => onChange({ ...value, rules: [...value.rules, { id: uid(), field: testable[0].id, op: testable[0].kinds.has("text") ? "contains" : "is", value: "" }] })}><Icon icon={Add01Icon} size={14} />{value.rules.length ? "Add another condition" : "Only show some items"}</button>
        </div>
      )}
    </div>
  );
}
