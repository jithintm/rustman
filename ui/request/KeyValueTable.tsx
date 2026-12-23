import { useEffect, useId, useRef, useState, type ClipboardEvent, type KeyboardEvent } from "react";
import { Attachment01Icon, Cancel01Icon, SquareLock02Icon, ViewIcon, ViewOffSlashIcon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import { Tooltip } from "@/components/arc/tooltip/tooltip";
import { pickFiles } from "@/api";
import { row } from "@/lib/make";
import { missing, type ScopedVar } from "@/lib/vars";
import { composing } from "@/shared/keys";
import { dismiss, notify, useStore } from "@/store";
import type { KeyValue } from "@/types";
import f from "./fields.module.css";
import styles from "./KeyValueTable.module.css";

export interface KeyValueTableProps {
  rows: KeyValue[];
  onChange: (rows: KeyValue[]) => void;
  /** Accessible name, such as "Headers". */
  label: string;
  keyPlaceholder?: string;
  valuePlaceholder?: string;
  /** Flags {{names}} that nothing defines. */
  vars?: Map<string, ScopedVar>;
  allowSecret?: boolean;
  allowFile?: boolean;
  /** Completions for the key column. */
  suggestions?: string[];
}

const MASK = "••••••";
const LINE = /^\s*(\/\/\s*)?[^\s:=]+\s*[:=]/;
function splitLine(line: string): { key: string; value: string; enabled: boolean } {
  const off = /^\s*\/\/\s?/.exec(line), text = line.slice(off?.[0].length ?? 0).trim();
  const colon = text.indexOf(": "), at = colon >= 0 ? colon : text.search(/[:=]/);
  return { key: (at < 0 ? text : text.slice(0, at)).trim(), value: at < 0 ? "" : text.slice(at + 1).trim(), enabled: !off };
}
const toText = (rows: KeyValue[]) => rows.filter((r) => r.key || r.value).map((r) => `${r.enabled ? "" : "// "}${r.key}: ${r.secret && r.value ? MASK : r.value}`).join("\n");
/** Lines keep the id and flags of the row with the same key, or else of the row in the same place. */
function fromText(text: string, base: KeyValue[]): KeyValue[] {
  const lines = text.split("\n").filter((l) => l.trim()).map(splitLine), free = new Set(base);
  const byKey = lines.map((l) => { const hit = [...free].find((r) => r.key === l.key); if (hit) free.delete(hit); return hit; });
  const claim = (r?: KeyValue) => { if (r && free.delete(r)) return r; };
  // A renamed secret still shows the mask. It takes its row first, so the mask itself is never stored as a value.
  const masked = lines.map((l, i) => (l.value === MASK && !byKey[i] ? claim(base[i]?.secret && free.has(base[i]) ? base[i] : [...free].find((r) => r.secret)) : undefined));
  return lines.map((l, i) => {
    const old = byKey[i] ?? masked[i] ?? claim(base[i]);
    return { ...(old ?? row()), ...l, value: l.value !== MASK ? l.value : old?.secret ? old.value : "" };
  });
}
function parsePaste(text: string, inKey: boolean): { key: string; value: string; enabled: boolean }[] | null {
  const lines = text.split(/\r?\n/).filter((l) => l.trim());
  if (lines.length > 1) return lines.every((l) => LINE.test(l)) ? lines.map(splitLine) : null;
  const one = lines[0]?.trim() ?? "";
  if (!inKey) return null;
  if (/^[^\s=&:/?]+=[^&\s]*(&[^=&\s]+=?[^&\s]*)+$/.test(one)) return [...new URLSearchParams(one)].map(([key, value]) => ({ key, value, enabled: true }));
  return /^[\w-]+:\s+\S/.test(one) ? [splitLine(one)] : null;
}

export function KeyValueTable({ rows, onChange, label, keyPlaceholder = "Name", valuePlaceholder = "Value", vars, allowSecret, allowFile, suggestions }: KeyValueTableProps) {
  // The blank row lives here, so showing the table never changes the request.
  const [blank, setBlank] = useState(() => row()), [revealed, setRevealed] = useState<string[]>([]), [bulk, setBulk] = useState<{ text: string; base: KeyValue[] } | null>(null);
  const root = useRef<HTMLDivElement>(null), latest = useRef({ rows, onChange }), undoRef = useRef<() => void>(undefined), listId = useId();
  latest.current = { rows, onChange };
  // An undo offered by a table that is gone would write over newer edits.
  useEffect(() => () => { const mine = useStore.getState().notices.find((n) => n.undo && n.undo === undoRef.current); if (mine) dismiss(mine); }, []);

  const shown = rows.some((r) => r.id === blank.id) ? rows : [...rows, blank];
  const patch = (id: string, change: Partial<KeyValue>) => {
    const { rows, onChange } = latest.current;
    if (rows.some((r) => r.id === id)) return onChange(rows.map((r) => (r.id === id ? { ...r, ...change } : r)));
    onChange([...rows, { ...blank, ...change }]); setBlank(row());
  };
  const remove = (r: KeyValue) => {
    const at = rows.indexOf(r);
    onChange(rows.filter((x) => x.id !== r.id));
    if (!r.key && !r.value) return;
    const undo = () => { const now = latest.current.rows; latest.current.onChange([...now.slice(0, at), r, ...now.slice(at)]); };
    undoRef.current = undo;
    notify("Removed row", r.key || undefined, undo);
  };
  const paste = (e: ClipboardEvent<HTMLInputElement>, r: KeyValue, inKey: boolean) => {
    const parsed = parsePaste(e.clipboardData.getData("text/plain"), inKey);
    if (!parsed) return;
    e.preventDefault();
    const at = rows.findIndex((x) => x.id === r.id), empty = !r.key && !r.value, made = parsed.map((p) => ({ ...row(), ...p }));
    onChange(at < 0 ? [...rows, ...made] : [...rows.slice(0, empty ? at : at + 1), ...made, ...rows.slice(at + 1)]);
  };
  const enter = (e: KeyboardEvent<HTMLInputElement>, index: number, col: "key" | "value") => {
    if (e.key !== "Enter" || e.metaKey || composing(e)) return;
    e.preventDefault();
    root.current?.querySelector<HTMLInputElement>(`[data-cell="${col}-${index + 1}"]`)?.focus();
  };
  const choose = async (id: string) => { const [path] = await pickFiles(); if (path) patch(id, { value: path }); };
  const unknown = (text: string) => (vars ? missing(text, vars) : []);

  return (
    <div ref={root} className={styles.table} role="group" aria-label={label}>
      <div className={styles.head}>
        <button type="button" className={styles.bulk} aria-pressed={!!bulk} onClick={() => setBulk(bulk ? null : { text: toText(rows), base: rows })}>{bulk ? "Edit as table" : "Edit as text"}</button>
      </div>
      {bulk ? (
        <textarea className={`${f.textarea} ${f.mono} ${styles.text}`} aria-label={`${label} as text`} spellCheck={false} autoFocus value={bulk.text} placeholder={"name: value\n// disabled: value"}
          onChange={(e) => { setBulk({ ...bulk, text: e.target.value }); onChange(fromText(e.target.value, bulk.base)); }} />
      ) : (
        <div className={styles.card}>{shown.map((r, i) => {
          const isBlank = !rows.includes(r), bad = [...unknown(r.key), ...unknown(r.value)], name = r.key || `row ${i + 1}`;
          const warn = bad.length ? `Not defined: ${bad.join(", ")}` : undefined;
          return (
            <div key={r.id} className={styles.row} data-off={!r.enabled || undefined}>
              <input type="checkbox" className={f.check} style={{ visibility: isBlank ? "hidden" : undefined }} checked={r.enabled} aria-label={`Send ${name}`} onChange={(e) => patch(r.id, { enabled: e.target.checked })} />
              <input className={`${styles.cell} ${styles.key}`} data-cell={`key-${i}`} data-unknown={unknown(r.key).length > 0 || undefined} title={warn} list={suggestions ? listId : undefined} value={r.key} placeholder={isBlank ? `Add ${keyPlaceholder.toLowerCase()}` : keyPlaceholder} aria-label={`${label} name, row ${i + 1}`} spellCheck={false} autoCapitalize="off" autoCorrect="off"
                onChange={(e) => patch(r.id, { key: e.target.value })} onPaste={(e) => paste(e, r, true)} onKeyDown={(e) => enter(e, i, "key")} />
              <input className={`${styles.cell} ${styles.value}`} data-cell={`value-${i}`} data-unknown={unknown(r.value).length > 0 || undefined} title={warn} type={r.secret && !revealed.includes(r.id) ? "password" : "text"} value={r.value} placeholder={r.isFile ? "File path" : valuePlaceholder} aria-label={`${label} value, row ${i + 1}`} spellCheck={false} autoCapitalize="off" autoCorrect="off" autoComplete="off"
                onChange={(e) => patch(r.id, { value: e.target.value })} onPaste={(e) => paste(e, r, false)} onKeyDown={(e) => enter(e, i, "value")} />
              <div className={styles.actions}>
                {allowFile && r.isFile && <button type="button" className={f.button} onClick={() => void choose(r.id)}>Choose</button>}
                {allowFile && <Tooltip content={r.isFile ? "Send as text" : "Send a file"}><button type="button" className={f.icon} aria-label={`File value for ${name}`} aria-pressed={r.isFile} onClick={() => patch(r.id, { isFile: !r.isFile })}><Icon icon={Attachment01Icon} size={14} /></button></Tooltip>}
                {allowSecret && r.secret && <button type="button" className={f.icon} aria-label={`Show ${name}`} aria-pressed={revealed.includes(r.id)} onClick={() => setRevealed((ids) => (ids.includes(r.id) ? ids.filter((x) => x !== r.id) : [...ids, r.id]))}><Icon icon={revealed.includes(r.id) ? ViewOffSlashIcon : ViewIcon} size={14} /></button>}
                {allowSecret && <Tooltip content={r.secret ? "Stop treating as secret" : "Mark as secret"}><button type="button" className={f.icon} aria-label={`Secret value for ${name}`} aria-pressed={r.secret} onClick={() => patch(r.id, { secret: !r.secret })}><Icon icon={SquareLock02Icon} size={14} /></button></Tooltip>}
                <button type="button" className={f.icon} style={{ visibility: isBlank ? "hidden" : undefined }} aria-label={`Remove ${name}`} onClick={() => remove(r)}><Icon icon={Cancel01Icon} size={14} /></button>
              </div>
            </div>
          );
        })}</div>
      )}
      {suggestions && <datalist id={listId}>{suggestions.map((s) => <option key={s} value={s} />)}</datalist>}
    </div>
  );
}
