import { useEffect, useRef, useState, type DragEvent } from "react";
import { Cancel01Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { api, pickFiles } from "@/api";
import { openFolder } from "@/folders";
import { requests } from "@/lib/tree";
import { addCollection, addEnvironment, notify, openTab, setDialog } from "@/store";
import type { ImportResult } from "@/types";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

interface Source { id: number; name: string; result?: ImportResult; error?: string }
const FORMATS = "cURL command, Postman collection or environment, OpenAPI or Swagger, .env file";
const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
const fileName = (path: string) => path.split("/").pop() ?? path;
let ids = 0;

async function read(name: string, parse: () => Promise<ImportResult>): Promise<Source> {
  try { return { id: ++ids, name, result: await parse() }; } catch (e) { return { id: ++ids, name, error: String(e) }; }
}

function Preview({ source, onRemove }: { source: Source; onRemove?: () => void }) {
  const r = source.result;
  return (
    <div className={s.card}>
      <header>
        <span className={`${s.grow} ${s.truncate}`}>{source.name}</span>
        {r && <span className={s.muted}>{r.format}</span>}
        {onRemove && <Button size="sm" variant="ghost" iconOnly aria-label={`Remove ${source.name}`} onClick={onRemove}><Icon icon={Cancel01Icon} size={14} /></Button>}
      </header>
      {source.error && <p className={s.warn} role="alert">{source.error}</p>}
      {r && (r.request || r.collections.length > 0 || r.environments.length > 0) && (
        <ul className="selectable">
          {r.request && <li>Request: {r.request.method} {r.request.url} (opens in a new tab)</li>}
          {r.collections.map((c) => <li key={c.id}>Collection: {c.name}, {plural(requests(c.items).length, "request")}</li>)}
          {r.environments.map((e) => <li key={e.id}>Environment: {e.name}, {plural(e.variables.length, "variable")}</li>)}
        </ul>
      )}
      {!!r?.warnings.length && <ul className={`${s.warn} selectable`} aria-label="Warnings">{r.warnings.map((w, i) => <li key={i}>{w}</li>)}</ul>}
    </div>
  );
}

export function ImportDialog({ dropped }: { dropped?: File[] }) {
  const [text, setText] = useState(""), [pasted, setPasted] = useState<Source | null>(null), [files, setFiles] = useState<Source[]>([]), [over, setOver] = useState(false);
  const box = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    setPasted(null);
    if (!text.trim()) return;
    let stale = false;
    const timer = setTimeout(() => void read("Pasted text", () => api.importText(text)).then((p) => !stale && setPasted(p)), 300);
    return () => { stale = true; clearTimeout(timer); };
  }, [text]);

  // A file dropped beside the drop area would otherwise replace the whole app with the file.
  useEffect(() => {
    const ignore = (e: Event) => e.preventDefault();
    window.addEventListener("dragover", ignore); window.addEventListener("drop", ignore);
    return () => { window.removeEventListener("dragover", ignore); window.removeEventListener("drop", ignore); };
  }, []);

  const add = async (items: Promise<Source>[]) => { const next = await Promise.all(items); setFiles((f) => [...f, ...next]); };
  const take = (list: File[]) => void add(list.map((f) => read(f.name, async () => api.importText(await f.text(), f.name))));
  const taken = useRef(false);
  useEffect(() => { if (dropped?.length && !taken.current) { taken.current = true; take(dropped); } }, []);
  const choose = async () => void add((await pickFiles(true, ["json", "yaml", "yml", "env", "txt"])).map((p) => read(fileName(p), () => api.importFile(p))));
  const [folderError, setFolderError] = useState("");
  /** A collection kept as files is not copied in, but followed. */
  const open = async () => { setFolderError(""); try { if (await openFolder()) setDialog(null); } catch (e) { setFolderError(String(e)); } };
  const drop = (e: DragEvent) => {
    e.preventDefault(); setOver(false);
    const list = [...e.dataTransfer.files];
    if (list.length) take(list);
    else setText(e.dataTransfer.getData("text"));
  };

  const sources = [...(pasted ? [pasted] : []), ...files];
  const results = sources.flatMap((x) => (x.result ? [x.result] : []));
  const collections = results.flatMap((r) => r.collections), environments = results.flatMap((r) => r.environments), opened = results.flatMap((r) => (r.request ? [r.request] : []));
  const summary = [collections.length && plural(collections.length, "collection"), environments.length && plural(environments.length, "environment"), opened.length && plural(opened.length, "request")].filter(Boolean).join(", ");
  const commit = () => {
    for (const c of collections) addCollection(c);
    for (const e of environments) addEnvironment(e);
    for (const r of opened) openTab(r);
    setDialog(null);
    notify(`Imported ${summary}`);
  };

  return (
    <Shell title="Import" description={FORMATS} width={640} tall focus={box}>
      <div className={`${s.scroll} ${s.drop}`} data-over={over} onDragOver={(e) => { e.preventDefault(); setOver(true); }} onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node) && setOver(false)} onDrop={drop}>
        <textarea ref={box} className={s.input} aria-label="Text to import" placeholder="Paste a cURL command or file contents, or drop files here" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} />
        <div className={s.field}>
          <span className={s.muted}>Nothing is added until you press Import.</span>
          <span className={s.inline}>
            <Button size="sm" variant="ghost" onClick={() => void open()}>Open folder</Button>
            <Button size="sm" variant="secondary" onClick={() => void choose()}>Choose files</Button>
          </span>
        </div>
        {folderError && <p className={s.warn} role="alert">{folderError}</p>}
        <div aria-live="polite">
          {sources.map((x) => <Preview key={x.id} source={x} onRemove={x === pasted ? undefined : () => setFiles((f) => f.filter((y) => y.id !== x.id))} />)}
        </div>
      </div>
      <div className={s.footer}>
        <p className={`${s.grow} ${s.muted}`}>{summary ? `Ready to add ${summary}.` : ""}</p>
        <Button size="sm" variant="secondary" onClick={() => setDialog(null)}>Cancel</Button>
        <Button size="sm" disabled={!summary} onClick={commit}>Import</Button>
      </div>
    </Shell>
  );
}
