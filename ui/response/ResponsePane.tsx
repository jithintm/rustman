import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Bookmark02Icon, BookmarkCheck01Icon, Cancel01Icon, Copy01Icon, Download01Icon, TextWrapIcon } from "@hugeicons/core-free-icons";
import { Badge } from "@/components/arc/badge/badge";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/arc/tabs/tabs";
import { Tooltip } from "@/components/arc/tooltip/tooltip";
import { diff } from "@/lib/diff";
import { bytes, duration, statusTone } from "@/lib/format";
import { cancel, hideResponse, keepResponse, patchSettings, patchTab, send, useStore } from "@/store";
import type { ResponseTab, Run, Tab } from "@/types";
import { Body } from "./Body";
import { Changes } from "./Changes";
import { Action, copy, Empty } from "./common";
import { Composer, Events } from "./Events";
import { GrpcBody, GrpcHeaders, Headers, Sent, Tests } from "./Panels";
import { parse } from "./parse";
import { saveBody } from "./save";
import s from "./ResponsePane.module.css";

function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => { const t = setInterval(() => setNow(Date.now()), 100); return () => clearInterval(t); }, []);
  return <span className={s.elapsed}>{duration(Math.max(0, now - since))}</span>;
}

function Failed({ tab, run }: { tab: Tab; run: Run }) {
  const tls = /certificate|\bTLS\b/i.test(run.error ?? "");
  return (
    <Empty title={run.status === "cancelled" ? "Request cancelled" : "Request failed"}>
      {run.status === "error" && <p className={`${s.error} selectable`} role="alert">{run.error}</p>}
      {tls && <span>For a test server with a self-signed certificate, turn off Verify TLS in the request settings.</span>}
      <div className={s.actions}>
        <Button size="sm" onClick={() => void send(tab.id)}>Try again</Button>
        {tls && <Button size="sm" variant="secondary" onClick={() => patchTab(tab.id, { requestTab: "settings" })}>Open settings</Button>}
      </div>
    </Empty>
  );
}

const LABEL: Record<ResponseTab, string> = { body: "Body", headers: "Headers", tests: "Tests", changes: "Changes", sent: "Sent", events: "Events" };

export function ResponsePane({ tab }: { tab: Tab }) {
  const run = useStore((st) => st.runs[tab.id]), wrap = useStore((st) => st.settings.wrap);
  const saved = useStore((st) => !!run && st.history.some((h) => h.id === run.id && h.saved));
  const protocol = tab.request.protocol;
  const base = useStore((st) => st.baselines[tab.id]), now = run?.http && !run.http.isBinary ? run.http : null, comparing = !!base && !!now && base.http !== now;
  // Large bodies are only compared once the tab is opened.
  const ready = comparing && (tab.responseTab === "changes" || base.http.body.length + now.body.length < 1_000_000);
  const changes = useMemo(() => { const a = ready ? parse(base.http) : null, b = ready ? parse(now!) : null; return a && b ? diff(a.value, b.value) : null; }, [ready, base, now]);

  if (!run) return (
    <div className={s.root}>
      <Empty title="No response yet">
        <span>Press <kbd className={s.kbd}>⌘ ↵</kbd> to {protocol === "websocket" ? "connect" : "send the request"}.</span>
      </Empty>
    </div>
  );

  const { http, grpc, events } = run;
  const socket = !http && !grpc && (protocol === "websocket" || events[0]?.event === "binary");
  const live = run.status === "sending" || run.status === "streaming";

  if (run.status === "sending") return (
    <div className={s.root}>
      <Empty title={protocol === "websocket" ? "Connecting" : "Waiting for the response"}>
        <span role="timer"><Elapsed since={run.startedAt} /></span>
        <Button size="sm" variant="secondary" onClick={() => cancel(tab.id)}>Cancel</Button>
      </Empty>
    </div>
  );
  if (!http && !grpc && !events.length && !(socket && !["error", "cancelled"].includes(run.status)))
    return <div className={s.root}>{run.status === "done" ? <Empty title="Nothing was received"><Button size="sm" onClick={() => void send(tab.id)}>Send again</Button></Empty> : <Failed tab={tab} run={run} />}</div>;

  const applies: ResponseTab[] = http ? ["body", "headers", "tests", ...(comparing ? ["changes" as const] : []), "sent", ...(events.length ? ["events" as const] : [])] : grpc ? ["body", "headers"] : ["events"];
  const active = applies.includes(tab.responseTab) ? tab.responseTab : applies[0];
  const passed = run.tests.filter((t) => t.pass).length;
  const connected = run.status === "streaming" && !events.some((e) => e.kind === "close");

  let summary: ReactNode;
  if (http) summary = (
    <>
      <Badge size="sm" tone={statusTone(http.status)}>{String(http.status)}</Badge>
      <span className={s.statusText}>{http.statusText}</span>
      <Tooltip content={`First byte ${duration(http.ttfbMs)}, download ${duration(Math.max(0, http.totalMs - http.ttfbMs))}`}><span className={s.stat} tabIndex={0}>{duration(http.totalMs)}</span></Tooltip>
      <span className={s.stat}>{bytes(http.sizeBytes)}</span>
      <span className={s.muted}>{http.httpVersion}</span>
    </>
  );
  else if (grpc) summary = (
    <>
      <Badge size="sm" tone={grpc.code === 0 ? "success" : "danger"}>{`${grpc.code} ${grpc.codeName}`}</Badge>
      <span className={`${s.statusText} selectable`}>{grpc.message}</span>
      <span className={s.stat}>{duration(grpc.totalMs)}</span>
    </>
  );
  else summary = (
    <>
      <span role="status"><Badge size="sm" dot tone={connected ? "success" : run.status === "error" ? "danger" : "neutral"}>{connected ? "Connected" : "Disconnected"}</Badge></span>
      {run.status === "error" && <span className={`${s.bad} selectable`}>{run.error}</span>}
      {connected && <span className={s.stat}><Elapsed since={run.startedAt} /></span>}
    </>
  );

  return (
    <div className={s.root}>
      <header className={s.header}>
        {summary}
        <div className={s.actions}>
          {live && <Button size="sm" variant="secondary" onClick={() => cancel(tab.id)}>{protocol === "websocket" ? "Disconnect" : "Stop"}</Button>}
          {!live && !http && !grpc && <Button size="sm" variant="secondary" onClick={() => void send(tab.id)}>Reconnect</Button>}
          {!live && run.entry && <Action label={saved ? "Saved in History. Click to undo" : "Save response"} icon={saved ? BookmarkCheck01Icon : Bookmark02Icon} aria-pressed={saved} onClick={() => void keepResponse(tab.id)} />}
          {http && !http.isBinary && <Action label={http.truncated ? "Copy the shown part of the body" : "Copy body"} icon={Copy01Icon} onClick={() => void copy(http.body, http.truncated ? "Copied the shown part of the body" : "Copied body")} />}
          {grpc && <Action label="Copy messages" icon={Copy01Icon} disabled={!grpc.messages.length} onClick={() => void copy(grpc.messages.join("\n"), "Copied messages")} />}
          {http && <Action label="Save body to file" icon={Download01Icon} onClick={() => void saveBody(http)} />}
          <Action label="Wrap lines" icon={TextWrapIcon} aria-pressed={wrap} onClick={() => patchSettings({ wrap: !wrap })} />
          <Action label="Close response (Esc)" icon={Cancel01Icon} onClick={() => hideResponse(tab.id)} />
        </div>
      </header>
      <Tabs className={s.tabs} value={active} onValueChange={(v) => patchTab(tab.id, { responseTab: v as ResponseTab })}>
        <div className={s.tabBar}>
          <TabsList aria-label="Response sections">
            {applies.map((id) => (
              <TabsTrigger key={id} value={id}>
                {LABEL[id]}
                {id === "headers" && <span className={s.count}>{http ? http.headers.length : grpc!.headers.length + grpc!.trailers.length}</span>}
                {id === "changes" && changes && <span className={s.count}>{changes.changes.length}{changes.more && "+"}</span>}
                {id === "tests" && run.tests.length > 0 && <span className={passed < run.tests.length ? s.failCount : s.count}>{passed}/{run.tests.length}</span>}
              </TabsTrigger>
            ))}
          </TabsList>
        </div>
        {/* Only the active panel is mounted: Arc's animated panels would keep two editors alive. */}
        <TabsContent key={active} value={active} forceMount className={s.panel}>
          {active === "body" && http && <Body key={run.id} res={http} runId={run.id} tabId={tab.id} wrap={wrap} />}
          {active === "body" && grpc && <GrpcBody key={run.id} res={grpc} wrap={wrap} />}
          {active === "headers" && (http ? <Headers key={run.id} headers={http.headers} /> : grpc && <GrpcHeaders res={grpc} />)}
          {active === "tests" && <Tests run={run} tab={tab} />}
          {active === "changes" && now && base && <Changes tabId={tab.id} res={now} base={base} result={changes} />}
          {active === "sent" && http && <Sent key={run.id} res={http} tab={tab} runId={run.id} />}
          {active === "events" && <Events key={run.id} events={events} wrap={wrap} />}
          {active === "events" && protocol === "websocket" && <Composer tabId={tab.id} connected={connected} />}
        </TabsContent>
      </Tabs>
    </div>
  );
}
