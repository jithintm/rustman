import { useState } from "react";
import { Cancel01Icon, Tick02Icon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import { maskUrl, SECRET } from "@/lib/secret";
import { effectiveAuth } from "@/lib/tree";
import { CodeEditor } from "@/shared/CodeEditor";
import { origin, patchTab, useStore } from "@/store";
import type { GrpcResponse, HttpResponse, Run, Tab } from "@/types";
import { CopyValue, Empty, Masked } from "./common";
import s from "./ResponsePane.module.css";

function HeaderTable({ headers, caption }: { headers: [string, string][]; caption: string }) {
  return (
    <table className={s.table}>
      <caption className="sr-only">{caption}</caption>
      <tbody>
        {headers.map(([name, value], i) => <tr key={i}><th scope="row">{name}</th><td className="mono"><CopyValue value={value} /></td></tr>)}
      </tbody>
    </table>
  );
}

export function Headers({ headers }: { headers: [string, string][] }) {
  const [filter, setFilter] = useState("");
  const needle = filter.toLowerCase(), many = headers.length > 15;
  const shown = many && needle ? headers.filter(([k, v]) => k.toLowerCase().includes(needle) || v.toLowerCase().includes(needle)) : headers;
  return (
    <div className={s.scroll}>
      {many && <div className={s.toolbar}><input className={s.input} type="search" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filter headers" aria-label="Filter headers" /></div>}
      {shown.length ? <HeaderTable headers={shown} caption="Response headers" /> : <Empty title={headers.length ? "No headers match" : "No headers"} />}
    </div>
  );
}

export function Tests({ run, tab }: { run: Run; tab: Tab }) {
  return (
    <div className={s.scroll}>
      {run.tests.length === 0 && (
        <Empty title="No tests ran">
          <span>Add assertions to check every response.</span>
          <button type="button" className={s.link} onClick={() => patchTab(tab.id, { requestTab: "tests" })}>Open the request's Tests tab</button>
        </Empty>
      )}
      {run.tests.length > 0 && (
        <ul className={s.list} aria-label="Test results">
          {run.tests.map((t) => (
            <li key={t.id} className={s.test} data-pass={t.pass}>
              <Icon icon={t.pass ? Tick02Icon : Cancel01Icon} />
              <strong>{t.pass ? "Passed" : "Failed"}</strong>
              <span className="selectable">{t.label}{!t.pass && t.detail && <small>{t.detail}</small>}</span>
            </li>
          ))}
        </ul>
      )}
      {run.extracted.length > 0 && (
        <>
          <h3 className={s.heading}>Saved to environment</h3>
          <table className={s.table}>
            <tbody>
              {run.extracted.map((x, i) => <tr key={i}><th scope="row">{x.variable}</th><td className="mono selectable">{SECRET.test(x.variable) ? <Masked key={run.id} value={x.value} /> : x.value}</td></tr>)}
            </tbody>
          </table>
        </>
      )}
    </div>
  );
}

export function Sent({ res, tab, runId }: { res: HttpResponse; tab: Tab; runId: string }) {
  // Select the string: effectiveAuth can return a new object each call, which would loop forever.
  const keyName = useStore((st) => effectiveAuth(st.collections, origin(tab), tab.request.auth).auth.key.toLowerCase());
  const secret = (name: string) => SECRET.test(name) || /^(key|sig)$/i.test(name) || (!!keyName && name.toLowerCase() === keyName);
  const [shown, setShown] = useState(false);
  // Credentials can also travel in the URL, as userinfo or an API key in the query.
  const masked = maskUrl(res.url, secret);
  return (
    <div className={s.scroll}>
      <h3 className={s.heading}>URL</h3>
      <p className={`${s.url} mono selectable`}>
        {shown ? res.url : masked}{" "}
        {masked !== res.url && <button type="button" className={s.link} aria-pressed={shown} onClick={() => setShown(!shown)}>{shown ? "Hide" : "Reveal"}</button>}
      </p>
      <h3 className={s.heading}>Request headers</h3>
      {res.requestHeaders.length === 0 ? <Empty title="No request headers recorded" /> : (
        <table className={s.table}>
          <tbody>
            {res.requestHeaders.map(([name, value], i) => <tr key={`${runId}-${i}`}><th scope="row">{name}</th><td className="mono selectable">{secret(name) ? <Masked value={value} /> : value}</td></tr>)}
          </tbody>
        </table>
      )}
    </div>
  );
}

export function GrpcBody({ res, wrap }: { res: GrpcResponse; wrap: boolean }) {
  const [at, setAt] = useState(0);
  const i = Math.min(at, res.messages.length - 1);
  if (!res.messages.length) return <Empty title="No response messages"><span>{res.code === 0 ? "The call finished without data." : "Check the status message above, then try again."}</span></Empty>;
  const message = res.messages[i];
  return (
    <div className={s.column}>
      {res.messages.length > 1 && (
        <ol className={s.messages} aria-label="Response messages">
          {res.messages.map((m, n) => (
            <li key={n}><button type="button" aria-current={n === i} onClick={() => setAt(n)}><span>{n + 1}</span><code className="mono">{m.length > 300 ? m.slice(0, 300) : m}</code></button></li>
          ))}
        </ol>
      )}
      <div className={s.fill}><CodeEditor key={res.id} value={message} language={message.length > 1_000_000 ? "text" : "json"} wrap={wrap} label={`Response message ${i + 1}`} /></div>
    </div>
  );
}

export function GrpcHeaders({ res }: { res: GrpcResponse }) {
  return (
    <div className={s.scroll}>
      <h3 className={s.heading}>Headers</h3>
      {res.headers.length ? <HeaderTable headers={res.headers} caption="Headers" /> : <p className={s.note}>No headers</p>}
      <h3 className={s.heading}>Trailers</h3>
      {res.trailers.length ? <HeaderTable headers={res.trailers} caption="Trailers" /> : <p className={s.note}>No trailers</p>}
    </div>
  );
}
