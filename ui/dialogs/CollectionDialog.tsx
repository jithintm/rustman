import { useMemo, useState } from "react";
import { Button } from "@/components/arc/button/button";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { api } from "@/api";
import { startFolder, stopFolder } from "@/folders";
import { effectiveAuth, find } from "@/lib/tree";
import { AuthForm } from "@/request/AuthForm";
import { useScope } from "@/request/hooks";
import { KeyValueTable } from "@/request/KeyValueTable";
import { patchCollection, patchFolder, useStore } from "@/store";
import type { Collection } from "@/types";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

function Files({ collection }: { collection: Collection }) {
  const problem = useStore((st) => st.folderProblems[collection.id]), [error, setError] = useState(""), [busy, setBusy] = useState(false);
  const act = async (what: () => Promise<unknown>) => { setBusy(true); setError(""); try { await what(); } catch (e) { setError(String(e)); } setBusy(false); };
  return (
    <>
      <section className={s.section} aria-label="Folder">
        <h3>{collection.folder ? "Kept as files" : "Keep as files in a folder"}</h3>
        <p className={s.muted}>One small text file per request, so you can keep the collection in Git and share it. Changes in Yonder are written to the files, and changes to the files show up in Yonder.</p>
        {collection.folder ? <>
          <div className={s.field}><span className={`${s.grow} selectable`} style={{ overflowWrap: "anywhere" }}>{collection.folder}</span><Button size="sm" variant="secondary" onClick={() => void act(() => api.showFolder(collection.folder!))}>Show in Finder</Button></div>
          <div className={s.field}><span className={`${s.grow} ${problem ? s.warn : s.muted}`} role="status">{problem ?? "In step with the folder."}</span><Button size="sm" variant="ghost" loading={busy} onClick={() => void act(() => stopFolder(collection.id))}>Stop using the folder</Button></div>
        </> : <div className={s.field}><span className={`${s.grow} ${s.muted}`}>A new folder named after the collection is made in the place you choose.</span><Button size="sm" loading={busy} onClick={() => void act(() => startFolder(collection.id))}>Choose a place</Button></div>}
        {error && <p className={s.warn} role="alert" style={{ paddingBottom: 8 }}>{error}</p>}
      </section>
      <section className={s.section} aria-label="Good to know">
        <h3>Good to know</h3>
        <ul className={s.muted} style={{ paddingLeft: 16, paddingBottom: 8, lineHeight: 1.7 }}>
          <li>Passwords, tokens and secret values stay out of the files. Everyone types in their own.</li>
          <li>If a request was changed on both sides, both versions are kept.</li>
          <li>Environments are not shared. Put shared values under Variables.</li>
          <li>To open a shared folder on another Mac, use Import, then Open folder.</li>
        </ul>
      </section>
    </>
  );
}

export function CollectionDialog({ id, start }: { id: string; start?: "files" }) {
  const collections = useStore((st) => st.collections), vars = useScope(id);
  const [view, setView] = useState<string>(start ?? "auth");
  const collection = collections.find((c) => c.id === id);
  const item = collection ? null : find(collections, id)?.item;
  const folder = item?.kind === "folder" ? item : null;
  const parent = useMemo(() => (folder ? effectiveAuth(collections, id, { ...folder.auth, mode: "inherit" }) : null), [collections, folder, id]);

  return (
    <Shell title={collection?.name ?? folder?.name ?? "Not found"} description={collection ? "Collection settings, shared by every request inside." : "Folder authorization, used by requests that inherit it."} width={600} tall>
      {collection && (
        <div className={s.bar}><SegmentedControl label="Section" value={view} onValueChange={setView} options={[{ value: "auth", label: "Authorization" }, { value: "variables", label: "Variables" }, { value: "files", label: "Files" }]} /></div>
      )}
      <div className={s.scroll}>
        {collection && view === "auth" && <AuthForm auth={collection.auth} allowInherit={false} vars={vars} onChange={(auth) => patchCollection(id, { auth })} />}
        {collection && view === "variables" && (
          <>
            <p className={s.muted}>The active environment wins when it defines the same name.</p>
            <KeyValueTable label="Variables" rows={collection.variables} allowSecret onChange={(variables) => patchCollection(id, { variables })} />
          </>
        )}
        {collection && view === "files" && <Files collection={collection} />}
        {folder && <AuthForm auth={folder.auth} allowInherit inheritedFrom={parent!.from ?? undefined} inheritedAuth={parent!.from ? parent!.auth : undefined} vars={vars} onChange={(auth) => patchFolder(id, { auth })} />}
        {!collection && !folder && <p className={s.muted}>This item no longer exists. Close the dialog and pick another.</p>}
      </div>
    </Shell>
  );
}
