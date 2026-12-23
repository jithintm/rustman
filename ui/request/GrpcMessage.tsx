import { Cancel01Icon } from "@hugeicons/core-free-icons";
import { create } from "zustand";
import { Icon } from "@/components/arc/lib/icons";
import { Switch } from "@/components/arc/switch/switch";
import { api, pickFiles } from "@/api";
import type { ScopedVar } from "@/lib/vars";
import { origin, patchRequest, prepare, useStore } from "@/store";
import type { Grpc, GrpcMethod, GrpcService, Tab } from "@/types";
import { draft } from "./hooks";
import { JsonEditor } from "./JsonEditor";
import f from "./fields.module.css";
import styles from "./RequestPane.module.css";

interface Loaded { services: GrpcService[]; loading: boolean; error: string | null }
const EMPTY: Loaded = { services: [], loading: false, error: null };
/** Loaded schemas by tab, kept while the app runs so switching tabs does not drop them. */
const useSchemas = create<Record<string, Loaded>>(() => ({}));
const latest: Record<string, symbol> = {};

const set = (tabId: string, patch: Partial<Grpc>) => { const now = draft(tabId); if (now) patchRequest(tabId, { grpc: { ...now.grpc, ...patch } }); };
async function load(tabId: string) {
  const tab = useStore.getState().tabs.find((t) => t.id === tabId);
  if (!tab) return;
  const mine = (latest[tabId] = Symbol());
  useSchemas.setState({ [tabId]: { ...(useSchemas.getState()[tabId] ?? EMPTY), loading: true, error: null } });
  try {
    const { request, vars } = prepare(tab.request, origin(tab)), services = await api.grpcDescribe(request, vars);
    if (latest[tabId] === mine) useSchemas.setState({ [tabId]: { services, loading: false, error: services.length ? null : "No services were found. Check the address or choose .proto files." } });
  } catch (e) {
    if (latest[tabId] === mine) useSchemas.setState({ [tabId]: { services: [], loading: false, error: String(e) } });
  }
}
const forget = (tabId: string) => { delete latest[tabId]; useSchemas.setState({ [tabId]: EMPTY }); };
const kind = (m: GrpcMethod) => (m.clientStreaming && m.serverStreaming ? "Bidirectional streaming" : m.clientStreaming ? "Client streaming" : m.serverStreaming ? "Server streaming" : "Unary");

export function GrpcMessage({ tab, vars }: { tab: Tab; vars: Map<string, ScopedVar> }) {
  const { grpc, url } = tab.request, id = tab.id;
  const { services, loading, error } = useSchemas((s) => s[id]) ?? EMPTY;
  const service = services.find((s) => s.name === grpc.service), method = service?.methods.find((m) => m.name === grpc.method);
  const protos = grpc.protoPaths;

  const choose = async () => {
    const picked = await pickFiles(true, ["proto"]), now = draft(id);
    if (!picked.length || !now) return;
    set(id, { protoPaths: [...new Set([...now.grpc.protoPaths, ...picked])] });
    void load(id);
  };
  const removeProto = (path: string) => {
    const left = protos.filter((p) => p !== path);
    set(id, { protoPaths: left });
    if (left.length) void load(id); else forget(id);
  };
  /** A sample only ever fills an empty editor. */
  const fill = (m: GrpcMethod | undefined) => { if (m && !draft(id)?.grpc.message.trim()) set(id, { message: m.sample }); };
  const pickService = (name: string) => { const first = services.find((s) => s.name === name)?.methods[0]; set(id, { service: name, method: first?.name ?? "" }); fill(first); };
  const pickMethod = (name: string) => { set(id, { method: name }); fill(service?.methods.find((m) => m.name === name)); };
  const options = (names: string[], current: string, what: string) => (
    <>
      <option value="" disabled>Choose a {what}</option>
      {current && !names.includes(current) && <option value={current}>{current} (not in schema)</option>}
      {names.map((n) => <option key={n}>{n}</option>)}
    </>
  );

  return (
    <>
      <div className={f.toolbar}>
        <Switch label="TLS" checked={grpc.tls} onCheckedChange={(tls) => set(id, { tls })} />
        <div className={f.spacer} />
        <button type="button" className={f.button} disabled={loading || (!protos.length && !url.trim())} onClick={() => void load(id)}>{loading ? "Loading…" : protos.length ? "Reload .proto files" : "Load from server"}</button>
        <button type="button" className={f.button} onClick={() => void choose()}>Choose .proto files</button>
      </div>
      {protos.length > 0 && (
        <ul className={styles.protos} aria-label="Proto files">
          {protos.map((path) => <li key={path}><span className={f.mono} title={path}>{path}</span><button type="button" className={f.icon} aria-label={`Remove ${path}`} onClick={() => removeProto(path)}><Icon icon={Cancel01Icon} size={14} /></button></li>)}
        </ul>
      )}
      {error && <p className={`${f.error} selectable`} role="alert">{error}</p>}
      {!services.length && !loading && <p className={f.hint}>{url.trim() || protos.length ? "Load a schema to pick from a list, or type the names." : "Enter the server address above, then load its schema."}</p>}
      <div className={styles.pickers}>
        {services.length ? <>
          <label className={f.field}>Service<select className={f.select} value={grpc.service} onChange={(e) => pickService(e.target.value)}>{options(services.map((s) => s.name), grpc.service, "service")}</select></label>
          <label className={f.field}>Method<select className={f.select} value={grpc.method} onChange={(e) => pickMethod(e.target.value)}>{options(service?.methods.map((m) => m.name) ?? [], grpc.method, "method")}</select></label>
        </> : <>
          <label className={f.field}>Service<input className={`${f.input} ${f.mono}`} value={grpc.service} placeholder="package.Service" spellCheck={false} onChange={(e) => set(id, { service: e.target.value })} /></label>
          <label className={f.field}>Method<input className={`${f.input} ${f.mono}`} value={grpc.method} placeholder="GetItem" spellCheck={false} onChange={(e) => set(id, { method: e.target.value })} /></label>
        </>}
      </div>
      {method && <p className={f.hint}>{kind(method)}{method.clientStreaming ? ". Send a JSON array, one item per message." : ""}</p>}
      <JsonEditor key={`${id}-message`} keep={`${id}-message`} label="Message" value={grpc.message} placeholder="{ }" vars={vars} onChange={(message) => set(id, { message })}>
        {method && <button type="button" className={f.button} title={grpc.message.trim() ? "Replaces the message. Undo with Cmd+Z in the editor." : undefined} onClick={() => set(id, { message: method.sample })}>Insert sample</button>}
      </JsonEditor>
    </>
  );
}
