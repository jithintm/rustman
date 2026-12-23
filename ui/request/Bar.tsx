import { useState } from "react";
import { FloppyDiskIcon, LayoutTwoColumnIcon, LayoutTwoRowIcon, SourceCodeIcon } from "@hugeicons/core-free-icons";
import { Badge } from "@/components/arc/badge/badge";
import { Icon } from "@/components/arc/lib/icons";
import { Tooltip } from "@/components/arc/tooltip/tooltip";
import { api } from "@/api";
import * as tree from "@/lib/tree";
import { joinQuery, splitQuery } from "@/lib/query";
import { duration, statusTone } from "@/lib/format";
import { missing } from "@/lib/vars";
import { cancel, isDirty, notify, origin, patchRequest, patchSettings, patchTab, rename, saveTab, send, showResponse, setDialog, useStore } from "@/store";
import { composing } from "@/shared/keys";
import { methodColor } from "@/shared/Method";
import type { Protocol, Request, Tab } from "@/types";
import { draft, useScope } from "./hooks";
import { UrlField } from "./UrlField";
import f from "./fields.module.css";
import styles from "./Bar.module.css";

const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const URL_HINT: Record<Protocol, string> = { http: "Enter a URL or paste a cURL command", grpc: "localhost:50051", websocket: "wss://example.com/socket" };

export function Bar({ tab }: { tab: Tab }) {
  const { request, savedId } = tab;
  const collections = useStore((s) => s.collections), layout = useStore((s) => s.settings.layout);
  const run = useStore((s) => s.runs[tab.id]), status = run?.status, hidden = useStore((s) => !!run && s.hiddenRuns[tab.id] === run.id);
  const scope = useScope(origin(tab)), hit = savedId ? tree.find(collections, savedId) : null;
  const running = status === "sending" || status === "streaming", ws = request.protocol === "websocket";
  const dirty = isDirty(tab, collections), unknown = missing(request.url, scope);

  // The field may be empty while being retyped. The request keeps its last real name.
  const [name, setName] = useState<string | null>(null);
  // Likewise a custom method while it is typed.
  const [custom, setCustom] = useState<string | null>(null);
  // The address as typed, until the request changes some other way. Rewriting it mid-word would move the cursor.
  const [typed, setTyped] = useState<{ text: string; url: string; params: Request["params"] } | null>(null);
  const hasQuery = request.protocol !== "grpc";
  const address = !hasQuery ? request.url : typed && typed.url === request.url && typed.params === request.params ? typed.text : joinQuery(request.url, request.params);
  const changeAddress = (text: string) => {
    if (!hasQuery) return patchRequest(tab.id, { url: text });
    const next = splitQuery(text, request.params);
    setTyped({ text, ...next });
    patchRequest(tab.id, next);
  };
  const isCustom = custom !== null || !METHODS.includes(request.method);
  const changeName = (value: string) => {
    setName(value);
    if (!value.trim()) return;
    if (hit) rename(savedId!, value); else patchRequest(tab.id, { name: value });
  };

  const importCurl = async (text: string) => {
    const keep = (why: string) => {
      // Fall back to a plain paste, so nothing copied is lost.
      patchRequest(tab.id, { url: text.replace(/[\r\n]+/g, "") });
      notify("Could not read that cURL command", why);
    };
    try {
      const { request: made, warnings } = await api.importText(text);
      const before = draft(tab.id);
      if (!before) return;
      if (!made) return keep("Check that the whole command was copied.");
      const { id, name, notes, assertions, extracts } = before;
      const filled: Request = { ...made, id, name, notes, assertions, extracts };
      patchRequest(tab.id, filled);
      if (made.body.mode !== "none") patchTab(tab.id, { requestTab: "body" });
      notify("Filled from cURL", warnings.join(" ") || undefined, () => {
        // Fields edited since keep the edit.
        const now = draft(tab.id);
        if (now) patchRequest(tab.id, Object.fromEntries(Object.entries(before).filter(([k]) => now[k as keyof Request] === filled[k as keyof Request])));
      });
    } catch (e) { if (draft(tab.id)) keep(String(e)); }
  };
  const sendLabel = running ? (ws ? "Disconnect" : "Cancel") : ws ? "Connect" : request.protocol === "grpc" ? "Call" : "Send";

  return (
    <header className={styles.bar}>
      <div className={styles.top} data-tauri-drag-region>
        {hit && <nav className={styles.crumbs} aria-label="Location" data-tauri-drag-region>{[hit.collection.name, ...hit.parents.map((p) => p.name)].map((part, i) => <span key={i} data-tauri-drag-region>{part}</span>)}</nav>}
        <input className={styles.name} style={{ width: `${(name ?? request.name).length + 3}ch` }} aria-label="Request name" value={name ?? request.name} spellCheck={false} onChange={(e) => changeName(e.target.value)} onBlur={() => setName(null)} onKeyDown={(e) => { if (!composing(e) && (e.key === "Enter" || e.key === "Escape")) e.currentTarget.blur(); }} />
        {dirty && <span className={styles.dirty} role="img" aria-label="Unsaved changes" title="Unsaved changes" />}
        <div className={f.spacer} data-tauri-drag-region />
        <button type="button" className={f.button} onClick={() => saveTab(tab.id)}><Icon icon={FloppyDiskIcon} size={14} />Save</button>
        <button type="button" className={f.button} onClick={() => setDialog({ kind: "code" })}><Icon icon={SourceCodeIcon} size={14} />Code</button>
        <Tooltip content={layout === "side" ? "Stack request and response" : "Place side by side"} side="bottom">
          <button type="button" className={f.icon} aria-label="Toggle layout" onClick={() => patchSettings({ layout: layout === "side" ? "stacked" : "side" })}><Icon icon={layout === "side" ? LayoutTwoRowIcon : LayoutTwoColumnIcon} /></button>
        </Tooltip>
      </div>
      <div className={styles.line}>
        <select className={styles.pick} aria-label="Protocol" value={request.protocol} onChange={(e) => patchRequest(tab.id, { protocol: e.target.value as Protocol })}>
          <option value="http">HTTP</option><option value="grpc">gRPC</option><option value="websocket">WebSocket</option>
        </select>
        {request.protocol === "http" && (isCustom ? (
          <span className={styles.custom} onBlur={(e) => {
            if (e.currentTarget.contains(e.relatedTarget)) return;
            setCustom(null);
          }}>
            <input className={`${styles.pick} ${styles.method}`} style={{ color: methodColor(request.method) }} aria-label="Custom method" autoFocus={custom !== null} value={custom ?? request.method} placeholder="METHOD" spellCheck={false}
              onChange={(e) => { const method = e.target.value.toUpperCase().replace(/[^!#$%&'*+.^_`|~0-9A-Z-]/g, ""); setCustom(method); if (method) patchRequest(tab.id, { method }); }} />
            <select className={styles.more} aria-label="Choose a standard method" value="" onChange={(e) => { setCustom(null); patchRequest(tab.id, { method: e.target.value }); }}>
              <option value="" disabled aria-label="Keep custom method" />{METHODS.map((m) => <option key={m}>{m}</option>)}
            </select>
          </span>
        ) : (
          <select className={`${styles.pick} ${styles.method}`} style={{ color: methodColor(request.method) }} aria-label="Method" value={request.method}
            onChange={(e) => { if (e.target.value) patchRequest(tab.id, { method: e.target.value }); else setCustom(""); }}>
            {METHODS.map((m) => <option key={m}>{m}</option>)}<option value="">Custom…</option>
          </select>
        ))}
        <div className={styles.url}>
          <UrlField value={address} hint={URL_HINT[request.protocol]} vars={scope} onChange={changeAddress} onEnter={() => void send(tab.id)} onCurl={(text) => void importCurl(text)} />
          {unknown.length > 0 && <span className={styles.warn} role="status" title={`Not defined in this environment: ${unknown.join(", ")}`}>Not defined: {unknown.join(", ")}</span>}
        </div>
        {hidden && run && <button type="button" className={`${f.button} ${styles.back}`} onClick={() => showResponse(tab.id)}>{run.http ? <><Badge size="sm" tone={statusTone(run.http.status)}>{String(run.http.status)}</Badge>{duration(run.http.totalMs)}</> : "Response"}<span className="sr-only">, show response</span></button>}
        <button type="button" className={styles.send} data-running={running || undefined} disabled={!running && !request.url.trim()} onClick={(e) => { if (e.detail > 1) return; if (running) cancel(tab.id); else void send(tab.id); }}>{sendLabel}</button>
      </div>
    </header>
  );
}
