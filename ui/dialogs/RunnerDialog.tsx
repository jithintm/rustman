import { useEffect, useRef, useState } from "react";
import { Alert02Icon, CancelCircleIcon, CheckmarkCircle02Icon, Loading03Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Checkbox } from "@/components/arc/checkbox/checkbox";
import { Icon } from "@/components/arc/lib/icons";
import { api } from "@/api";
import { duration } from "@/lib/format";
import { uid } from "@/lib/make";
import { find, requests } from "@/lib/tree";
import { execute, useStore } from "@/store";
import { Method } from "@/shared/Method";
import type { TestResult } from "@/types";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

interface Result { state: "running" | "pass" | "fail" | "cancelled"; status?: number; ms?: number; tests?: TestResult[]; error?: string }
interface Token { stopped: boolean; runId: string; wake?: () => void }

export function RunnerDialog({ targetId }: { targetId: string }) {
  const collections = useStore((st) => st.collections);
  const collection = collections.find((c) => c.id === targetId), folder = collection ? null : find(collections, targetId)?.item;
  const target = collection ?? (folder?.kind === "folder" ? folder : null);
  const list = requests(target?.items ?? []);
  const [off, setOff] = useState<Set<string>>(new Set()), [delay, setDelay] = useState(0), [stopOnFail, setStopOnFail] = useState(false);
  const [results, setResults] = useState<Record<string, Result>>({}), [running, setRunning] = useState(false), [open, setOpen] = useState(""), [took, setTook] = useState<number | null>(null);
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

  const chosen = list.filter((r) => r.protocol === "http" && !off.has(r.id));
  const run = async () => {
    const t: Token = { stopped: false, runId: "" }, started = performance.now();
    token.current = t;
    setRunning(true); setResults({}); setOpen(""); setTook(null);
    const set = (id: string, result: Result) => setResults((all) => ({ ...all, [id]: result }));
    for (const [i, { id }] of chosen.entries()) {
      if (i && delay > 0) await new Promise<void>((done) => { const timer = setTimeout(done, delay); t.wake = () => { clearTimeout(timer); done(); }; });
      if (t.stopped) break;
      // Read again each time: the request may have been edited, and extracted variables are applied by execute.
      const hit = find(useStore.getState().collections, id);
      if (hit?.item.kind !== "request") continue;
      const { kind: _, ...request } = hit.item;
      const runId = uid();
      t.runId = runId;
      set(id, { state: "running" });
      let result: Result;
      try {
        const { http, tests } = await execute(request, id, runId);
        const pass = tests.length ? tests.every((x) => x.pass) : http!.status < 400;
        result = { state: pass ? "pass" : "fail", status: http!.status, ms: http!.totalMs, tests };
      } catch (e) { result = { state: "fail", error: String(e) }; }
      if (t.stopped) { set(id, { state: "cancelled" }); break; }
      set(id, result);
      if (stopOnFail && result.state === "fail") break;
    }
    setTook(performance.now() - started);
    setRunning(false);
  };

  const count = (state: Result["state"]) => Object.values(results).filter((r) => r.state === state).length;
  const skipped = list.filter((r) => r.protocol !== "http").length;
  const summary = took === null ? (running ? `Running ${Object.keys(results).length} of ${chosen.length}` : `${chosen.length} of ${list.length} selected`)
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
      <div className={s.scroll}>
        {list.length === 0 ? <div className={s.empty}><p>There are no requests here yet. Add a request, then run it again.</p></div> : (
          <ul className={s.list}>
            {list.map((r) => {
              const http = r.protocol === "http", result = results[r.id];
              return (
                <li key={r.id}>
                  <div className={s.row} data-selected={open === r.id}>
                    <Checkbox aria-label={`Include ${r.name}`} disabled={running || !http} checked={http && !off.has(r.id)}
                      onCheckedChange={(v) => setOff((set) => { const next = new Set(set); if (v === true) next.delete(r.id); else next.add(r.id); return next; })} />
                    <button type="button" className={s.rowButton} disabled={!result} aria-expanded={result ? open === r.id : undefined} onClick={() => setOpen(open === r.id ? "" : r.id)}>
                      <span className={s.method}><Method request={r} /></span>
                      <span className={`${s.grow} ${s.truncate}`}>{r.name}</span>
                      {!http && <span className={s.result}>Skipped, {r.protocol === "grpc" ? "gRPC" : "WebSocket"}</span>}
                      {result && (
                        <>
                          {result.status !== undefined && <span className={s.result}>{result.status} · {duration(result.ms!)}</span>}
                          {!!result.tests?.length && <span className={s.result}>{result.tests.filter((t) => t.pass).length}/{result.tests.length} tests</span>}
                          <span className={result.state === "pass" ? s.pass : result.state === "fail" ? s.fail : s.result} role="img" aria-label={{ running: "Running", pass: "Passed", fail: "Failed", cancelled: "Cancelled" }[result.state]}>
                            <Icon icon={{ running: Loading03Icon, pass: CheckmarkCircle02Icon, fail: CancelCircleIcon, cancelled: Alert02Icon }[result.state]} />
                          </span>
                        </>
                      )}
                    </button>
                  </div>
                  {open === r.id && result && (
                    <ul className={`${s.details} selectable`}>
                      {result.error && <li className={s.fail}>{result.error}</li>}
                      {result.tests?.map((t) => <li key={t.id} className={t.pass ? s.pass : s.fail}>{t.pass ? "Passed" : "Failed"}: {t.label}{t.detail && `. ${t.detail}`}</li>)}
                      {!result.error && !result.tests?.length && <li>{result.state === "running" ? "Waiting for the response." : result.state === "cancelled" ? "Cancelled before a response arrived." : "No tests on this request. It passes when the status is below 400."}</li>}
                    </ul>
                  )}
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
