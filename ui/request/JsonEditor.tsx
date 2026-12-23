import { useDeferredValue, useMemo, useState } from "react";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { CodeEditor } from "@/shared/CodeEditor";
import { prettyJson } from "@/lib/format";
import type { ScopedVar } from "@/lib/vars";
import { patchSettings, useStore } from "@/store";
import { jsonProblem } from "./json";
import { JsonForm } from "./JsonForm";
import f from "./fields.module.css";
import styles from "./RequestPane.module.css";

interface Props { value: string; onChange: (value: string) => void; label: string; placeholder?: string; keep: string; vars: Map<string, ScopedVar>; children?: React.ReactNode }

/** JSON as a form or as code, with a validity note and Format. Both edit the same text. Key it by tab and field. */
export function JsonEditor({ value, onChange, label, placeholder, keep, vars, children }: Props) {
  const view = useStore((s) => s.settings.bodyView), show = (bodyView: "form" | "code") => patchSettings({ bodyView });
  // The text Format could not handle, so the reason goes away on the next edit.
  const [kept, setKept] = useState<string | null>(null);
  // Deferred, so checking a large body does not hold up typing.
  const settled = useDeferredValue(value), problem = useMemo(() => jsonProblem(settled), [settled]);
  const format = () => { const out = prettyJson(value); if (out === null) setKept(value); else onChange(out); };
  return (
    <div className={styles.editorBlock}>
      <div className={f.toolbar}>
        <span className={styles.editorLabel}>{label}</span>
        {view === "code" && value.trim() && (problem ? <p className={f.error} role="status">Invalid JSON: {problem}</p> : <span className={f.hint}>Valid JSON</span>)}
        <div className={f.spacer} />
        {children}
        {view === "code" && <button type="button" className={f.button} disabled={!value.trim()} onClick={format}>Format</button>}
        <SegmentedControl label={`Edit ${label} as`} value={view} onValueChange={(v) => show(v as "form" | "code")} options={[{ value: "form", label: "Fields" }, { value: "code", label: "Code" }]} />
      </div>
      {view === "form" ? <JsonForm text={value} onChange={onChange} label={label} vars={vars} onCode={() => show("code")} /> : <>
        {kept === value && <p className={f.hint} role="status">{problem ? "Left as is. Fix the error above, then format." : "Left as is, because formatting would not keep comments, trailing commas or unquoted variables."}</p>}
        <div className={styles.editor}><CodeEditor value={value} onChange={onChange} language="json" keep={keep} label={label} placeholder={placeholder} vars={vars} /></div>
      </>}
    </div>
  );
}
