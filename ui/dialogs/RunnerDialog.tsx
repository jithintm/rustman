import { useEffect, useRef, useState } from "react";
import { Alert02Icon, CancelCircleIcon, CheckmarkCircle02Icon, Loading03Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Checkbox } from "@/components/arc/checkbox/checkbox";
import { Icon } from "@/components/arc/lib/icons";
import { api, pickFiles, type Vars } from "@/api";
import { duration } from "@/lib/format";
import { uid } from "@/lib/make";
import { readRows, type Rows } from "@/lib/rows";
import { find, requests } from "@/lib/tree";
import { execute, prepare, useStore } from "@/store";
import { Method } from "@/shared/Method";
import type { Request, TestResult } from "@/types";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

interface Result { state: "running" | "pass" | "fail" | "cancelled"; status?: string; ms?: number; tests?: TestResult[]; error?: string }
interface Token { stopped: boolean; runId: string; wake?: () => void }

/** gRPC has no tests, so it passes when the call does. */
async function runOne(request: Request, id: string, runId: ReturnType<typeof uid>, extra: Vars): Promise<Result> {
  if (request.protocol === "grpc") {
    const { request: ready, vars } = prepare(request, id, extra), reply = await api.grpcCall(runId, ready, vars);
    return { state: reply.code === 0 ? "pass" : "fail", status: reply.codeName, ms: reply.totalMs, error: reply.code === 0 ? undefined : reply.message || reply.codeName };
  }
  const { http, tests } = await execute(request, id, runId, extra);
  const pass = tests.length ? tests.every((x) => x.pass) : http!.status < 400;
  return { state: pass ? "pass" : "fail", status: String(http!.status), ms: http!.totalMs, tests };
}
/** Several rows of one request as one line. */
function total(results: Result[]): Result | undefined {
  if (results.length < 2) return results[0];
  const state = (["running", "fail", "cancelled"] as const).find((x) => results.some((r) => r.state === x)) ?? "pass";
  return { state, status: `${results.filter((r) => r.state === "pass").length}/${results.length} rows` };
}

export function RunnerDialog({ targetId }: { targetId: string }) {
  const collections = useStore((st) => st.collections);
  const collection = collections.find((c) => c.id === targetId), folder = collection ? null : find(collections, targetId)?.item;
  const target = collection ?? (folder?.kind === "folder" ? folder : null);
  const list = requests(target?.items ?? []);
  const [off, setOff] = useState<Set<string>>(new Set()), [delay, setDelay] = useState(0), [stopOnFail, setStopOnFail] = useState(false);
  const [results, setResults] = useState<Record<string, Result[]>>({}), [running, setRunning] = useState(false), [open, setOpen] = useState(""), [took, setTook] = useState<number | null>(null);
  const [csv, setCsv] = useState<Rows | null>(null), [csvError, setCsvError] = useState("");
  const chooseCsv = async () => {
    const [path] = await pickFiles(false, ["csv", "tsv", "txt"]);
    if (!path) return;
    setCsvError("");
    try { setCsv(readRows(path.split("/").pop()!, await api.readCsv(path))); setResults({}); setTook(null); } catch (e) { setCsvError(String(e)); }
  };
  const token = useRef<Token | null>(null), runButton = useRef<HTMLButtonElement>(null);

  const stop = () => {
    const t = token.current;
    if (!t || t.stopped) return;
    t.stopped = true;
    if (t.runId) void api.cancel(t.runId);
    t.wake?.();
  };
  // Closing the dialog by any route cancels the run.
  useEffect(() => stop, []);

  const chosen = list.filter((r) => r.protocol !== "websocket" && !off.has(r.id));
  const run = async () => {
    const t: Token = { stopped: false, runId: "" }, started = performance.now();
    token.current = t;
    setRunning(true); setResults({}); setOpen(""); setTook(null);
    // By row, so running the same request again does not hide how it went before.
    const set = (id: string, row: number, result: Result) => setResults((all) => { const mine = [...(all[id] ?? [])]; mine[row] = result; return { ...all, [id]: mine }; });
    let first = true;
    rows: for (const [row, extra] of (csv?.rows ?? [{}]).entries()) for (const { id } of chosen) {
      if (!first && delay > 0) await new Promise<void>((done) => { const timer = setTimeout(done, delay); t.wake = () => { clearTimeout(timer); done(); }; });
      first = false;
      if (t.stopped) break rows;
      // Read again each time: the request may have been edited, and extracted variables are applied by execute.
      const hit = find(useStore.getState().collections, id);
      if (hit?.item.kind !== "request") continue;
      const { kind: _, ...request } = hit.item;
      const runId = uid();
      t.runId = runId;
      set(id, row, { state: "running" });
      let result: Result;
      try { result = await runOne(request, id, runId, extra); } catch (e) { result = { state: "fail", error: String(e) }; }
      if (t.stopped) { set(id, row, { state: "cancelled" }); break rows; }
      set(id, row, result);
      if (stopOnFail && result.state === "fail") break rows;
    }
    setTook(performance.now() - started);
    setRunning(false);
  };

  const count = (state: Result["state"]) => Object.values(results).flat().filter((r) => r.state === state).length;
  const skipped = list.filter((r) => r.protocol === "websocket").length, planned = chosen.length * (csv?.rows.length ?? 1);
  const summary = took === null ? (running ? `Running ${Object.values(results).flat().length} of ${planned}` : `${chosen.length} of ${list.length} selected${csv ? `, ${planned} in all with ${csv.rows.length} rows` : ""}`)
    : [`${count("pass")} passed`, `${count("fail")} failed`, skipped && `${skipped} skipped`, token.current?.stopped && "cancelled", duration(took)].filter(Boolean).join(", ");

  return (
    <Shell title={`Run ${target?.name ?? "requests"}`} width={720} tall focus={runButton}>
      <div className={s.bar}>
        <label className={s.muted} htmlFor="run-delay">Delay (ms)</label>
        <input id="run-delay" className={`${s.input} ${s.number}`} type="number" min={0} step={100} disabled={running} value={delay} onChange={(e) => setDelay(Math.max(0, Number(e.target.value) || 0))} />
        <Checkbox label="Stop on first failure" disabled={running} checked={stopOnFail} onCheckedChange={(v) => setStopOnFail(v === true)} />
        <span className={s.grow} />
        <Button size="sm" variant="ghost" disabled={running} onClick={() => setOff(off.size ? new Set() : new Set(list.map((r) => r.id)))}>{off.size ? "Select all" : "Select none"}</Button>
      </div>
      <div className={s.bar} style={{ paddingTop: 0 }}>
        {csv ? <>
          <span className={`${s.grow} ${s.truncate}`}>{csv.file}<span className={s.muted}>{`  ${csv.rows.length} ${csv.rows.length === 1 ? "row" : "rows"} with ${csv.names.map((n) => `{{${n}}}`).join(", ")}`}</span></span>
          <Button size="sm" variant="ghost" disabled={running} onClick={() => { setCsv(null); setResults({}); setTook(null); }}>Remove</Button>
        </> : <>
          <span className={`${s.grow} ${csvError ? s.warn : s.muted}`} role="status">{csvError || "Run once for every row of a spreadsheet. Column names become variables."}</span>
          <Button size="sm" variant="secondary" disabled={running} onClick={() => void chooseCsv()}>Use a CSV file</Button>
        </>}
      </div>
      <div className={s.scroll}>
        {list.length === 0 ? <div className={s.empty}><p>There are no requests here yet. Add a request, then run it again.</p></div> : (
          <ul className={s.list}>
            {list.map((r) => {
              const can = r.protocol !== "websocket", each = results[r.id] ?? [], result = total(each);
              return (
                <li key={r.id}>
                  <div className={s.row} data-selected={open === r.id}>
                    <Checkbox aria-label={`Include ${r.name}`} disabled={running || !can} checked={can && !off.has(r.id)}
                      onCheckedChange={(v) => setOff((set) => { const next = new Set(set); if (v === true) next.delete(r.id); else next.add(r.id); return next; })} />
                    <button type="button" className={s.rowButton} disabled={!result} aria-expanded={result ? open === r.id : undefined} onClick={() => setOpen(open === r.id ? "" : r.id)}>
                      <span className={s.method}><Method request={r} /></span>
                      <span className={`${s.grow} ${s.truncate}`}>{r.name}</span>
                      {!can && <span className={s.result}>Skipped, WebSocket</span>}
                      {result && (
                        <>
                          {result.status !== undefined && <span className={s.result}>{result.status}{result.ms !== undefined && ` · ${duration(result.ms)}`}</span>}
                          {!!result.tests?.length && <span className={s.result}>{result.tests.filter((t) => t.pass).length}/{result.tests.length} tests</span>}
                          <span className={result.state === "pass" ? s.pass : result.state === "fail" ? s.fail : s.result} role="img" aria-label={{ running: "Running", pass: "Passed", fail: "Failed", cancelled: "Cancelled" }[result.state]}>
                            <Icon icon={{ running: Loading03Icon, pass: CheckmarkCircle02Icon, fail: CancelCircleIcon, cancelled: Alert02Icon }[result.state]} />
                          </span>
                        </>
                      )}
                    </button>
                  </div>
                  {open === r.id && each.map((one, row) => (
                    <ul key={row} className={`${s.details} selectable`}>
                      {csv && <li><strong style={{ fontWeight: 500 }}>Row {row + 1}</strong> {Object.entries(csv.rows[row] ?? {}).slice(0, 3).map(([k, v]) => `${k}: ${v.slice(0, 40)}`).join(", ")}{one.status && `. ${one.status}`}</li>}
                      {one.error && <li className={s.fail}>{one.error}</li>}
                      {one.tests?.map((t) => <li key={t.id} className={t.pass ? s.pass : s.fail}>{t.pass ? "Passed" : "Failed"}: {t.label}{t.detail && `. ${t.detail}`}</li>)}
                      {!one.error && !one.tests?.length && <li>{one.state === "running" ? "Waiting for the response." : one.state === "cancelled" ? "Cancelled before a response arrived." : r.protocol === "grpc" ? "The call passes when its code is OK." : "No tests on this request. It passes when the status is below 400."}</li>}
                    </ul>
                  ))}
                </li>
              );
            })}
          </ul>
        )}
      </div>
      <div className={s.footer}>
        <p className={`${s.grow} ${s.muted}`} role="status">{summary}</p>
        {running
          ? <Button size="sm" variant="secondary" onClick={stop}>Cancel run</Button>
          : <Button ref={runButton} size="sm" disabled={!chosen.length} onClick={() => void run()}>{took === null ? "Run" : "Run again"}</Button>}
      </div>
    </Shell>
  );
}
