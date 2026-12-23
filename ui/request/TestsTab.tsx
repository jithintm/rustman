import { Cancel01Icon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import { uid } from "@/lib/make";
import { patchRequest } from "@/store";
import type { Assertion, Extract, Op, Source, Tab } from "@/types";
import f from "./fields.module.css";
import styles from "./RequestPane.module.css";

const SOURCES: [Source, string][] = [["status", "Status"], ["time", "Time (ms)"], ["header", "Header"], ["body", "Body"]];
const OPS: [Op, string][] = [["equals", "equals"], ["notEquals", "does not equal"], ["contains", "contains"], ["exists", "exists"], ["lessThan", "is less than"], ["greaterThan", "is greater than"]];
const hasPath = (s: Source) => s === "header" || s === "body";

function Common({ item, index, kind, onChange }: { item: Assertion | Extract; index: number; kind: string; onChange: (patch: Partial<Assertion> & Partial<Extract>) => void }) {
  return (
    <>
      <input type="checkbox" className={f.check} checked={item.enabled} aria-label={`Run ${kind} ${index + 1}`} onChange={(e) => onChange({ enabled: e.target.checked })} />
      <select className={f.select} aria-label={`Source, ${kind} ${index + 1}`} value={item.source} onChange={(e) => onChange({ source: e.target.value as Source })}>
        {SOURCES.map(([value, text]) => <option key={value} value={value}>{text}</option>)}
      </select>
      {hasPath(item.source) && (
        <input className={`${f.input} ${f.mono} ${styles.grow}`} aria-label={`Path, ${kind} ${index + 1}`} spellCheck={false} value={item.path}
          placeholder={item.source === "header" ? "content-type" : "$.data[0].id"} onChange={(e) => onChange({ path: e.target.value })} />
      )}
    </>
  );
}
const Remove = ({ label, onClick }: { label: string; onClick: () => void }) => <button type="button" className={f.icon} aria-label={label} onClick={onClick}><Icon icon={Cancel01Icon} size={14} /></button>;

export function TestsTab({ tab }: { tab: Tab }) {
  const { assertions, extracts } = tab.request;
  const setA = (assertions: Assertion[]) => patchRequest(tab.id, { assertions }), setX = (extracts: Extract[]) => patchRequest(tab.id, { extracts });
  return (
    <>
      <section className={styles.section} aria-label="Assertions">
        <h3>Assertions</h3>
        <p className={f.hint}>Checked after each response. Status equals 200, or body $.data[0].id exists.</p>
        {assertions.map((a, i) => {
          const patch = (p: Partial<Assertion>) => setA(assertions.map((x) => (x.id === a.id ? { ...x, ...p } : x)));
          return (
            <div key={a.id} className={styles.testRow}>
              <Common item={a} index={i} kind="assertion" onChange={patch} />
              <select className={f.select} aria-label={`Comparison, assertion ${i + 1}`} value={a.op} onChange={(e) => patch({ op: e.target.value as Op })}>{OPS.map(([value, text]) => <option key={value} value={value}>{text}</option>)}</select>
              <input className={`${f.input} ${f.mono} ${styles.grow}`} aria-label={`Expected value, assertion ${i + 1}`} spellCheck={false} disabled={a.op === "exists"} value={a.op === "exists" ? "" : a.value} placeholder={a.op === "exists" ? "" : "Expected"} onChange={(e) => patch({ value: e.target.value })} />
              <Remove label={`Remove assertion ${i + 1}`} onClick={() => setA(assertions.filter((x) => x.id !== a.id))} />
            </div>
          );
        })}
        <button type="button" className={f.button} onClick={() => setA([...assertions, { id: uid(), enabled: true, source: "status", path: "", op: "equals", value: "200" }])}>Add assertion</button>
      </section>
      <section className={styles.section} aria-label="Save to variable">
        <h3>Save to variable</h3>
        <p className={f.hint}>Copies part of a response into the active environment, so the next request can use it. Body $.token saved as token.</p>
        {extracts.map((x, i) => {
          const patch = (p: Partial<Extract>) => setX(extracts.map((y) => (y.id === x.id ? { ...y, ...p } : y)));
          return (
            <div key={x.id} className={styles.testRow}>
              <Common item={x} index={i} kind="variable" onChange={patch} />
              <span className={f.hint}>as</span>
              <input className={`${f.input} ${f.mono} ${styles.grow}`} aria-label={`Variable name, variable ${i + 1}`} spellCheck={false} value={x.variable} placeholder="Variable name" onChange={(e) => patch({ variable: e.target.value })} />
              <Remove label={`Remove variable ${i + 1}`} onClick={() => setX(extracts.filter((y) => y.id !== x.id))} />
            </div>
          );
        })}
        <button type="button" className={f.button} onClick={() => setX([...extracts, { id: uid(), enabled: true, source: "body", path: "", variable: "" }])}>Add variable</button>
      </section>
    </>
  );
}
