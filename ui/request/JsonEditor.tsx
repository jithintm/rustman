import { useDeferredValue, useMemo, useState } from "react";
import { CodeEditor } from "@/shared/CodeEditor";
import { prettyJson } from "@/lib/format";
import type { ScopedVar } from "@/lib/vars";
import { jsonProblem } from "./json";
import f from "./fields.module.css";
import styles from "./RequestPane.module.css";

interface Props { value: string; onChange: (value: string) => void; label: string; placeholder?: string; keep: string; vars: Map<string, ScopedVar>; children?: React.ReactNode }

/** JSON editor with a validity note and Format. Key it by tab and field. */
export function JsonEditor({ value, onChange, label, placeholder, keep, vars, children }: Props) {
  // The text Format could not handle, so the reason goes away on the next edit.
  const [kept, setKept] = useState<string | null>(null);
  // Deferred, so checking a large body does not hold up typing.
  const settled = useDeferredValue(value), problem = useMemo(() => jsonProblem(settled), [settled]);
  const format = () => { const out = prettyJson(value); if (out === null) setKept(value); else onChange(out); };
  return (
    <div className={styles.editorBlock}>
      <div className={f.toolbar}>
        <span className={styles.editorLabel}>{label}</span>
        {value.trim() && (problem ? <p className={f.error} role="status">Invalid JSON: {problem}</p> : <span className={f.hint}>Valid JSON</span>)}
        <div className={f.spacer} />
        {children}
        <button type="button" className={f.button} disabled={!value.trim()} onClick={format}>Format</button>
      </div>
      {kept === value && <p className={f.hint} role="status">{problem ? "Left as is. Fix the error above, then format." : "Left as is, because formatting would not keep comments, trailing commas or unquoted variables."}</p>}
      <div className={styles.editor}><CodeEditor value={value} onChange={onChange} language="json" keep={keep} label={label} placeholder={placeholder} vars={vars} /></div>
    </div>
  );
}
