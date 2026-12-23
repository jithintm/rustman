import type { GraphQLSchema } from "graphql";
import { create } from "zustand";
import { api } from "@/api";
import { INTROSPECTION, operations, readSchema, skeleton, type Kind } from "@/lib/graphql";
import { body as emptyBody, uid } from "@/lib/make";
import type { ScopedVar } from "@/lib/vars";
import { CodeEditor } from "@/shared/CodeEditor";
import { notify, origin, patchRequest, prepare, useStore } from "@/store";
import type { Body, Tab } from "@/types";
import { draft } from "./hooks";
import f from "./fields.module.css";
import styles from "./RequestPane.module.css";

interface Loaded { schema?: GraphQLSchema; loading: boolean; error: string }
/** By tab, kept while the app runs so switching tabs does not drop them. */
const useSchemas = create<Record<string, Loaded>>(() => ({}));

async function load(tabId: string) {
  const tab = useStore.getState().tabs.find((t) => t.id === tabId);
  if (!tab) return;
  const put = (now: Loaded) => useSchemas.setState({ [tabId]: now });
  put({ schema: useSchemas.getState()[tabId]?.schema, loading: true, error: "" });
  try {
    // The same address, headers and auth as the request itself. It is not added to history.
    const { request, vars } = prepare({ ...tab.request, method: "POST", body: { ...emptyBody(), mode: "graphql", graphqlQuery: INTROSPECTION } }, origin(tab));
    const answer = await api.httpSend(uid(), request, vars);
    if (answer.truncated) throw "The list of fields is too large to load.";
    if (answer.status >= 400 && !answer.body.trim().startsWith("{")) throw `The server answered ${answer.status} ${answer.statusText}.`;
    put({ schema: readSchema(answer.body), loading: false, error: "" });
  } catch (e) { put({ loading: false, error: String(e) }); }
}

const KINDS: [Kind, string][] = [["query", "Queries"], ["mutation", "Mutations"]];

export function GraphqlQuery({ tab, vars, set }: { tab: Tab; vars: Map<string, ScopedVar>; set: (patch: Partial<Body>) => void }) {
  const id = tab.id, { schema, loading, error } = useSchemas((s) => s[id]) ?? { loading: false, error: "", schema: undefined };
  const lists = schema ? KINDS.map(([kind, label]) => ({ kind, label, names: operations(schema, kind) })).filter((l) => l.names.length) : [];
  const start = (value: string) => {
    const [kind, name] = value.split(" "), before = draft(id)?.body;
    if (!schema || !before) return;
    const { query, variables } = skeleton(schema, kind as Kind, name);
    set({ graphqlQuery: query, graphqlVariables: variables });
    if (before.graphqlQuery.trim()) notify("Replaced the query", undefined, () => { const now = draft(id); if (now) patchRequest(id, { body: { ...now.body, graphqlQuery: before.graphqlQuery, graphqlVariables: before.graphqlVariables } }); });
  };
  return (
    <div className={`${styles.editorBlock} ${styles.query}`}>
      <div className={f.toolbar}>
        <span className={styles.editorLabel}>Query</span>
        {schema && <span className={f.hint}>Suggestions appear as you type</span>}
        <div className={f.spacer} />
        {lists.length > 0 && (
          <select className={f.select} aria-label="Start from" value="" onChange={(e) => start(e.target.value)}>
            <option value="" disabled>Start from…</option>
            {lists.map((l) => <optgroup key={l.kind} label={l.label}>{l.names.map((n) => <option key={n} value={`${l.kind} ${n}`}>{n}</option>)}</optgroup>)}
          </select>
        )}
        <button type="button" className={f.button} disabled={loading || !tab.request.url.trim()} onClick={() => void load(id)}>{loading ? "Loading…" : schema ? "Reload fields" : "Load fields from server"}</button>
      </div>
      {error && <p className={`${f.error} selectable`} role="alert">{error}</p>}
      <div className={styles.editor}><CodeEditor key={`${id}-query`} keep={`${id}-query`} language="graphql" label="GraphQL query" placeholder="query { }" value={tab.request.body.graphqlQuery} vars={vars} schema={schema} onChange={(graphqlQuery) => set({ graphqlQuery })} /></div>
    </div>
  );
}
