import { useMemo } from "react";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/arc/tabs/tabs";
import { pullQuery } from "@/lib/query";
import { effectiveAuth } from "@/lib/tree";
import { origin, patchRequest, patchTab, useStore } from "@/store";
import type { Request, RequestTab, Tab } from "@/types";
import { AuthForm } from "./AuthForm";
import { Bar } from "./Bar";
import { BodyTab } from "./BodyTab";
import { GrpcMessage } from "./GrpcMessage";
import { useScope } from "./hooks";
import { KeyValueTable } from "./KeyValueTable";
import { SettingsTab } from "./SettingsTab";
import { TestsTab } from "./TestsTab";
import f from "./fields.module.css";
import styles from "./RequestPane.module.css";

const TABS: Record<Request["protocol"], [RequestTab, string][]> = {
  http: [["params", "Params"], ["headers", "Headers"], ["body", "Body"], ["auth", "Auth"], ["tests", "Tests"], ["settings", "Settings"], ["notes", "Notes"]],
  grpc: [["body", "Message"], ["headers", "Metadata"], ["auth", "Auth"], ["settings", "Settings"]],
  websocket: [["params", "Params"], ["headers", "Headers"], ["auth", "Auth"], ["settings", "Settings"]],
};
const HEADERS = ["Accept", "Accept-Encoding", "Accept-Language", "Authorization", "Cache-Control", "Content-Type", "Cookie", "Host", "If-Match", "If-Modified-Since", "If-None-Match", "Origin", "Pragma", "Referer", "User-Agent", "X-API-Key", "X-Correlation-ID", "X-Forwarded-For", "X-Request-ID"];

function count(r: Request, tab: RequestTab): number | string {
  const rows = (list: Request["params"]) => list.filter((x) => x.enabled && x.key).length;
  if (tab === "params") return rows(pullQuery(r.url, r.params).params);
  if (tab === "headers") return rows(r.protocol === "grpc" ? r.grpc.metadata : r.headers);
  if (tab === "tests") return r.assertions.filter((a) => a.enabled).length + r.extracts.filter((x) => x.enabled).length;
  const on = tab === "body" ? r.protocol === "http" && r.body.mode !== "none" : tab === "auth" ? r.auth.mode !== "inherit" && r.auth.mode !== "none" : tab === "notes" && !!r.notes.trim();
  return on ? "•" : 0;
}

export function RequestPane({ tab }: { tab: Tab }) {
  const { request, id } = tab, from = origin(tab), tabs = TABS[request.protocol];
  // A tab that this protocol lacks falls back here without forgetting the choice.
  const shown = tabs.some(([t]) => t === tab.requestTab) ? tab.requestTab : tabs[0][0];
  const vars = useScope(from);
  const query = useMemo(() => pullQuery(request.url, request.params), [request.url, request.params]);
  const collections = useStore((s) => s.collections);
  const inherited = effectiveAuth(collections, from, request.auth);

  return (
    <Tabs className={styles.root} value={shown} onValueChange={(v) => patchTab(id, { requestTab: v as RequestTab })}>
      <div className={styles.strip}>
        <TabsList aria-label="Request sections">
          {tabs.map(([value, text]) => {
            const n = count(request, value);
            return <TabsTrigger key={value} value={value}>{text}{n !== 0 && <span className={styles.count}>{n}</span>}</TabsTrigger>;
          })}
        </TabsList>
      </div>
      <TabsContent forceMount value={shown} className={styles.content}>
        {shown === "params" && <KeyValueTable key={`${id}-params`} label="Query parameters" rows={query.params} vars={vars} onChange={(params) => patchRequest(id, { url: query.url, params })} />}
        {shown === "headers" && (request.protocol === "grpc"
          ? <KeyValueTable key={`${id}-metadata`} label="Metadata" rows={request.grpc.metadata} vars={vars} onChange={(metadata) => patchRequest(id, { grpc: { ...request.grpc, metadata } })} />
          : <KeyValueTable key={`${id}-headers`} label="Headers" keyPlaceholder="Header" suggestions={HEADERS} rows={request.headers} vars={vars} onChange={(headers) => patchRequest(id, { headers })} />)}
        {shown === "body" && (request.protocol === "grpc" ? <GrpcMessage tab={tab} vars={vars} /> : <BodyTab tab={tab} vars={vars} />)}
        {shown === "auth" && <AuthForm auth={request.auth} allowInherit inheritedFrom={inherited.from ?? undefined} inheritedAuth={inherited.from ? inherited.auth : undefined} vars={vars} verifyTls={request.settings.verifyTls} onChange={(auth) => patchRequest(id, { auth })} />}
        {shown === "tests" && <TestsTab tab={tab} />}
        {shown === "settings" && <SettingsTab key={id} tab={tab} />}
        {shown === "notes" && <textarea className={`${f.textarea} ${styles.notes}`} aria-label="Notes" placeholder="Write down what this request is for and how to use it." value={request.notes} onChange={(e) => patchRequest(id, { notes: e.target.value })} />}
      </TabsContent>
    </Tabs>
  );
}
RequestPane.Bar = Bar;
