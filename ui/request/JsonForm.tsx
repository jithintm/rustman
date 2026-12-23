import { useEffect, useMemo, useRef, useState } from "react";
import { Add01Icon, ArrowRight01Icon, Cancel01Icon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import { Switch } from "@/components/arc/switch/switch";
import { add, blankLike, convert, freeKey, isNumber, parse, remove, setKey, setValue, type Kind, type Node } from "@/lib/jsonform";
import { missing, type ScopedVar } from "@/lib/vars";
import { dismiss, notify, useStore } from "@/store";
import f from "./fields.module.css";
import styles from "./JsonForm.module.css";

const KINDS: [Kind, string][] = [["text", "Text"], ["number", "Number"], ["boolean", "Yes / no"], ["group", "Group"], ["list", "List"], ["null", "Empty"]];
interface Props { text: string; onChange: (text: string) => void; label: string; vars: Map<string, ScopedVar>; onCode: () => void }

/** Holds what is typed until it is a number, so "-" or "1." can be on the way to one. */
function NumberInput({ value, label, unknown, onChange }: { value: string; label: string; unknown: boolean; onChange: (v: string) => void }) {
  const [typed, setTyped] = useState<string | null>(null), bad = typed !== null && !isNumber(typed.trim());
  return <input className={styles.cell} inputMode="decimal" aria-label={label} aria-invalid={bad || undefined} data-unknown={bad || unknown || undefined} title={bad ? "Type a number, or a variable such as {{amount}}" : undefined} spellCheck={false} value={typed ?? value}
    onChange={(e) => { setTyped(e.target.value); if (isNumber(e.target.value.trim())) onChange(e.target.value.trim()); }} onBlur={() => setTyped(null)} />;
}

/** The JSON text as rows. Every change edits the text in place, so switching to code and back loses nothing. */
export function JsonForm({ text, onChange, label, vars, onCode }: Props) {
  const read = useMemo(() => { try { return { root: parse(text), error: "" }; } catch (e) { return { root: null, error: (e as Error).message }; } }, [text]);
  const [closed, setClosed] = useState<Set<string>>(new Set()), focus = useRef<string | null>(null), box = useRef<HTMLDivElement>(null);
  const latest = useRef({ text, onChange }), undoRef = useRef<() => void>(undefined); latest.current = { text, onChange };
  // A new row is ready to type in.
  useEffect(() => {
    if (focus.current === null) return;
    const row = box.current?.querySelector(`[data-path="${CSS.escape(focus.current)}"]`), list = row?.parentElement?.dataset.list !== undefined, input = row?.querySelector<HTMLElement>(list ? `.${styles.cell}:not(.${styles.key})` : `.${styles.cell}`) ?? row?.querySelector<HTMLElement>("button");
    focus.current = null;
    input?.focus(); if (input instanceof HTMLInputElement) input.select();
  }, [text]);
  // An undo offered by a form that is gone would write over newer edits.
  useEffect(() => () => { const mine = useStore.getState().notices.find((n) => n.undo && n.undo === undoRef.current); if (mine) dismiss(mine); }, []);

  const grow = (parent: Node, path: string) => {
    const last = parent.children.at(-1);
    setClosed((all) => { const next = new Set(all); next.delete(path); return next; });
    focus.current = `${path}/${parent.children.length}`;
    onChange(add(text, parent, last && parent.kind === "list" ? blankLike(last.node) : '""', freeKey(parent)));
  };
  const drop = (parent: Node, index: number, name: string) => {
    const before = text, after = remove(text, parent, index);
    onChange(after);
    const undo = () => { if (latest.current.text === after) latest.current.onChange(before); else notify("Could not undo", "The body has changed since."); };
    undoRef.current = undo;
    notify(`Removed ${name}`, undefined, undo);
  };

  const control = (node: Node, name: string) => {
    const unknown = missing(node.value, vars).length > 0, put = (literal: string) => onChange(setValue(text, node, literal));
    const shared = { className: styles.cell, "aria-label": name, "data-unknown": unknown || undefined, title: unknown ? `Not defined: ${missing(node.value, vars).join(", ")}` : undefined, spellCheck: false, autoCapitalize: "off", autoCorrect: "off", autoComplete: "off" };
    switch (node.kind) {
      // A one-line box would drop the line breaks.
      case "text": return node.value.includes("\n") ? <textarea {...shared} rows={Math.min(8, node.value.split("\n").length)} value={node.value} onChange={(e) => put(JSON.stringify(e.target.value))} /> : <input {...shared} placeholder="Value" value={node.value} onChange={(e) => put(JSON.stringify(e.target.value))} />;
      case "number": case "variable": return <NumberInput value={node.value} label={name} unknown={unknown} onChange={put} />;
      case "boolean": return <span className={styles.grow}><Switch aria-label={name} checked={node.value === "true"} onCheckedChange={(on) => put(String(on))} /></span>;
      case "null": return <span className={`${styles.grow} ${f.hint}`}>null</span>;
      default: return <span className={`${styles.grow} ${f.hint}`}>{node.children.length} {node.kind === "list" ? (node.children.length === 1 ? "item" : "items") : node.children.length === 1 ? "field" : "fields"}</span>;
    }
  };
  const kindPicker = (node: Node, name: string) => (
    <select className={styles.kind} aria-label={`Type of ${name}`} value={node.kind === "variable" ? "number" : node.kind} onChange={(e) => onChange(setValue(text, node, convert(node, e.target.value as Kind)))}>
      {KINDS.map(([kind, title]) => <option key={kind} value={kind}>{title}</option>)}
    </select>
  );
  const branch = (node: Node, path: string, name: string) => (
    <div className={path ? styles.nested : styles.rows} role="group" aria-label={name} data-list={node.kind === "list" || undefined}>
      {node.children.map((child, i) => {
        const at = `${path}/${i}`, own = node.kind === "group" ? child.key || "unnamed field" : `${name}, item ${i + 1}`, holds = child.node.kind === "group" || child.node.kind === "list", open = !closed.has(at);
        return (
          <div key={i} data-path={at}>
            <div className={styles.row}>
              {holds ? <button type="button" className={styles.caret} data-open={open || undefined} aria-expanded={open} aria-label={`${open ? "Close" : "Open"} ${own}`} onClick={() => setClosed((all) => { const next = new Set(all); if (!next.delete(at)) next.add(at); return next; })}><Icon icon={ArrowRight01Icon} size={14} /></button> : <span className={styles.caret} />}
              {node.kind === "group" ? <input className={`${styles.cell} ${styles.key}`} aria-label={`Name of ${own}`} placeholder="Name" spellCheck={false} autoCapitalize="off" autoCorrect="off" value={child.key}
                title={node.children.some((c) => c !== child && c.key === child.key) ? "Another field has this name" : undefined} data-unknown={node.children.some((c) => c !== child && c.key === child.key) || undefined} onChange={(e) => onChange(setKey(text, child, e.target.value))} /> : <span className={`${styles.index} ${f.hint}`}>{i + 1}</span>}
              {kindPicker(child.node, own)}
              {control(child.node, own)}
              <button type="button" className={f.icon} aria-label={`Remove ${own}`} onClick={() => drop(node, i, own)}><Icon icon={Cancel01Icon} size={14} /></button>
            </div>
            {holds && open && branch(child.node, at, own)}
          </div>
        );
      })}
      <button type="button" className={styles.add} onClick={() => grow(node, path)}><Icon icon={Add01Icon} size={14} />{node.kind === "list" ? "Add item" : "Add field"}{path && node.kind === "group" && !/, item \d+$/.test(name) ? ` to ${name}` : ""}</button>
    </div>
  );

  if (read.error) return <div className={styles.empty}><p className={f.error} role="status">{read.error}.</p><p className={f.hint}>The form cannot show this. Nothing was changed.</p><button type="button" className={f.button} onClick={onCode}>Open as code</button></div>;
  if (!read.root) return (
    <div className={styles.empty}>
      <button type="button" className={f.button} onClick={() => { focus.current = "/0"; onChange('{\n  "field": ""\n}'); }}><Icon icon={Add01Icon} size={14} />Add field</button>
      <input className={f.input} aria-label="Paste JSON" placeholder="or paste JSON here" value="" onChange={(e) => onChange(e.target.value)} onPaste={(e) => { e.preventDefault(); const pasted = e.clipboardData.getData("text/plain"); if (pasted.trim()) onChange(pasted); }} />
    </div>
  );
  const root = read.root;
  return (
    <div ref={box} className={styles.form}>
      {root.kind === "group" || root.kind === "list" ? branch(root, "", label) : <div className={styles.row}>{kindPicker(root, label)}{control(root, label)}</div>}
    </div>
  );
}
