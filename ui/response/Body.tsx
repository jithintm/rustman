import { useDeferredValue, useMemo, useState } from "react";
import { FilterHorizontalIcon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { Icon } from "@/components/arc/lib/icons";
import { jsonPath } from "@/lib/check";
import { apply, ready, shape, type Picked } from "@/lib/pick";
import { bytes } from "@/lib/format";
import { CodeEditor, type CodeLanguage } from "@/shared/CodeEditor";
import type { HttpResponse } from "@/types";
import { copy, Empty } from "./common";
import { FilterPanel } from "./FilterPanel";
import { saveBody } from "./save";
import s from "./ResponsePane.module.css";

const LARGE = 1_000_000;
const parsed = new WeakMap<HttpResponse, { value: unknown } | null>();
type RawJson = { rawJSON?: (text: string) => unknown };

/** Parsed once per response. Numbers a double cannot hold keep their original text where the engine allows it. */
function parse(res: HttpResponse) {
  if (!parsed.has(res)) {
    const raw = (JSON as RawJson).rawJSON;
    const keep = (_: string, v: unknown, context?: { source?: string }) => (raw && typeof v === "number" && context?.source && String(v) !== context.source ? raw(context.source) : v);
    try { parsed.set(res, { value: JSON.parse(res.body, keep) }); } catch { parsed.set(res, null); }
  }
  return parsed.get(res);
}

// Comes before the whole document, so nothing in it can load ahead of the policy.
const GUARD = `<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:"><meta http-equiv="x-dns-prefetch-control" content="off"><base target="_blank"><style>a,area{pointer-events:none!important}</style>`;

/** Kept per tab, so a filter survives sending again and switching tabs. */
interface Filter extends Picked { open: boolean; byPath: boolean; path: string }
const filters = new Map<string, Filter>();
const NONE: Filter = { open: false, byPath: false, path: "", fields: [], rules: [] };

type View = "pretty" | "raw" | "preview";

export function Body({ res, runId, tabId, wrap }: { res: HttpResponse; runId: string; tabId: string; wrap: boolean }) {
  const mime = res.contentType.split(";")[0].trim().toLowerCase();
  const image = !!res.imageBase64, html = !res.isBinary && mime.includes("html");
  const [chosen, setView] = useState<View>(res.isBinary && image ? "preview" : "pretty");
  const [filter, setFilter] = useState(() => filters.get(tabId) ?? NONE), late = useDeferredValue(filter);
  const change = (patch: Partial<Filter>) => { const next = { ...filter, ...patch }; filters.set(tabId, next); setFilter(next); };
  const view: View = res.isBinary ? "preview" : chosen === "preview" && !image && !html ? "pretty" : chosen;
  const isJson = res.pretty !== null;

  const root = useMemo(() => { const json = filter.open && isJson ? parse(res) : null; return json ? shape(json.value) : null; }, [filter.open, res, isJson]);
  const result = useMemo(() => {
    // A dot or bracket still being typed is not a mistake yet.
    const path = late.byPath ? late.path.trim().replace(/[.[]+$/, "") : "", picking = !late.byPath && (late.fields.length > 0 || late.rules.some(ready));
    if (!isJson || (!picking && (!path || path === "$"))) return null;
    const json = parse(res);
    if (!json) return { error: "Only complete JSON can be filtered.", text: "", empty: false, note: "" };
    if (picking) {
      const { value, empty, kept, of } = apply(json.value, late);
      return { error: "", empty, text: JSON.stringify(value, null, 2), note: of ? `${kept} of ${of} items` : "Filtered" };
    }
    try {
      const hits = jsonPath(json.value, path);
      return { error: "", empty: !hits.length, note: `${hits.length} ${hits.length === 1 ? "match" : "matches"}`, text: JSON.stringify(hits.length === 1 ? hits[0] : hits, null, 2) };
    } catch (e) { return { error: (e as Error).message, text: "", empty: false, note: "" }; }
  }, [res, late, isJson]);
  const clear = () => change({ path: "", fields: [], rules: [] });

  const filtering = view === "pretty" && !!result && !result.error;
  const text = filtering ? result.text : view === "raw" ? res.body : res.pretty ?? res.body;
  const language: CodeLanguage = view === "raw" || text.length > LARGE ? "text" : isJson || mime.includes("json") ? "json" : mime.includes("html") ? "html" : mime.includes("xml") ? "xml" : "text";

  if (res.sizeBytes === 0) return <Empty title="Empty body"><span>The server sent headers only.</span></Empty>;
  if (res.isBinary && !image) return (
    <Empty title="Binary response">
      <span>{mime || "Unknown type"}, {bytes(res.sizeBytes)}. Save it to open it in another app.</span>
      <Button size="sm" variant="secondary" onClick={() => void saveBody(res)}>Save to file</Button>
    </Empty>
  );
  return (
    <div className={s.column}>
      {res.truncated && !(view === "preview" && image) && (
        <div className={s.banner} role="status">
          <span>Only the first part of this {bytes(res.sizeBytes)} body is shown.</span>
          <Button size="sm" variant="secondary" onClick={() => void saveBody(res)}>Save full body</Button>
        </div>
      )}
      {!res.isBinary && (
        <div className={s.toolbar}>
          <SegmentedControl label="Body view" value={view} onValueChange={(v) => setView(v as View)}
            options={[{ value: "pretty", label: "Pretty" }, { value: "raw", label: "Raw" }, ...(image || html ? [{ value: "preview", label: "Preview" }] : [])]} />
          {view === "pretty" && isJson && <Button size="sm" variant="secondary" aria-expanded={filter.open} onClick={() => change({ open: !filter.open })}><Icon icon={FilterHorizontalIcon} size={14} />Filter</Button>}
          {view === "pretty" && result && <>
            <span className={result.error ? s.bad : s.muted} role="status">{result.error || result.note}</span>
            {!result.error && <button type="button" className={s.link} onClick={() => void copy(result.text)}>Copy</button>}
            <button type="button" className={s.link} onClick={clear}>Clear</button>
          </>}
          {view === "pretty" && isJson && filter.open && <button type="button" className={`${s.link} ${s.push}`} onClick={() => change({ byPath: !filter.byPath })}>{filter.byPath ? "Choose fields" : "Use a path"}</button>}
        </div>
      )}
      {view === "pretty" && isJson && filter.open && (filter.byPath
        ? <div className={s.toolbar}><input className={`${s.input} mono`} value={filter.path} onChange={(e) => change({ path: e.target.value })} onKeyDown={(e) => e.key === "Escape" && change({ path: "" })}
            placeholder="$.products[*].title" aria-label="Filter JSON by path" aria-invalid={!!result?.error} spellCheck={false} autoCorrect="off" autoCapitalize="off" /></div>
        : root && <FilterPanel key={runId} root={root} value={filter} onChange={change} />)}
      <div className={s.fill}>
        {view === "preview" ? (
          image ? <div className={s.image}><img src={`data:${mime || "image/png"};base64,${res.imageBase64}`} alt="Response image preview" /></div>
            : <iframe className={s.frame} title="HTML preview" sandbox="" srcDoc={GUARD + res.body} />
        ) : filtering && result.empty ? <Empty title="Nothing to show"><span>{late.byPath ? "Nothing in this response matches that path." : "This response has none of the chosen fields."}</span><Button size="sm" variant="secondary" onClick={clear}>Clear filter</Button></Empty>
          : <CodeEditor key={runId} value={text} language={language} wrap={wrap} label={filtering ? "Filtered response body" : "Response body"} />}
      </div>
    </div>
  );
}
