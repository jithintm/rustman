import { pickFiles } from "@/api";
import { CodeEditor } from "@/shared/CodeEditor";
import type { ScopedVar } from "@/lib/vars";
import { patchRequest } from "@/store";
import type { Body, BodyMode, Tab } from "@/types";
import { draft } from "./hooks";
import { JsonEditor } from "./JsonEditor";
import { KeyValueTable } from "./KeyValueTable";
import f from "./fields.module.css";
import styles from "./RequestPane.module.css";

const MODES: [BodyMode, string][] = [["none", "None"], ["json", "JSON"], ["text", "Text"], ["xml", "XML"], ["form", "Form"], ["multipart", "Multipart"], ["graphql", "GraphQL"], ["binary", "Binary"]];

export function BodyTab({ tab, vars }: { tab: Tab; vars: Map<string, ScopedVar> }) {
  const body = tab.request.body, id = tab.id;
  const set = (patch: Partial<Body>) => { const now = draft(id); if (now) patchRequest(id, { body: { ...now.body, ...patch } }); };
  const choose = async () => { const [filePath] = await pickFiles(); if (filePath) set({ filePath }); };
  return (
    <>
      <div className={styles.modes} role="radiogroup" aria-label="Body type">
        {MODES.map(([mode, text]) => <label key={mode}><input type="radio" className="sr-only" name={`body-${id}`} checked={body.mode === mode} onChange={() => set({ mode })} /><span>{text}</span></label>)}
      </div>
      {body.mode === "none" && <p className={f.hint}>No body is sent. Pick a type above to add one.</p>}
      {body.mode === "json" && <JsonEditor key={`${id}-json`} keep={`${id}-json`} label="JSON body" value={body.json} placeholder='{ "name": "value" }' vars={vars} onChange={(json) => set({ json })} />}
      {(body.mode === "text" || body.mode === "xml") && (
        <div className={styles.editor}>
          <CodeEditor key={`${id}-${body.mode}`} keep={`${id}-${body.mode}`} language={body.mode} label={`${body.mode === "xml" ? "XML" : "Text"} body`} placeholder={body.mode === "xml" ? "<root></root>" : "Type the body"} value={body[body.mode]} vars={vars} onChange={(text) => set(body.mode === "xml" ? { xml: text } : { text })} />
        </div>
      )}
      {(body.mode === "form" || body.mode === "multipart") && (
        <KeyValueTable key={`${id}-${body.mode}`} label={body.mode === "form" ? "Form fields" : "Multipart fields"} rows={body[body.mode]} vars={vars} allowFile={body.mode === "multipart"} onChange={(rows) => set(body.mode === "form" ? { form: rows } : { multipart: rows })} />
      )}
      {body.mode === "graphql" && <>
        <div className={`${styles.editorBlock} ${styles.query}`}>
          <span className={styles.editorLabel}>Query</span>
          <div className={styles.editor}><CodeEditor key={`${id}-query`} keep={`${id}-query`} language="graphql" label="GraphQL query" placeholder="query { }" value={body.graphqlQuery} vars={vars} onChange={(graphqlQuery) => set({ graphqlQuery })} /></div>
        </div>
        <JsonEditor key={`${id}-variables`} keep={`${id}-variables`} label="Variables" placeholder='{ "id": 1 }' value={body.graphqlVariables} vars={vars} onChange={(graphqlVariables) => set({ graphqlVariables })} />
      </>}
      {body.mode === "binary" && (
        <div className={f.form}>
          <label className={f.field}>File
            <input className={`${f.input} ${f.mono}`} value={body.filePath} placeholder="Choose a file or type its path" spellCheck={false} onChange={(e) => set({ filePath: e.target.value })} />
          </label>
          <div className={f.toolbar}>
            <button type="button" className={f.button} onClick={() => void choose()}>Choose file</button>
            <button type="button" className={f.button} disabled={!body.filePath} onClick={() => set({ filePath: "" })}>Clear</button>
          </div>
        </div>
      )}
    </>
  );
}
