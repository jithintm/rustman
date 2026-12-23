import { useState } from "react";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { effectiveAuth, find } from "@/lib/tree";
import { AuthForm } from "@/request/AuthForm";
import { KeyValueTable } from "@/request/KeyValueTable";
import { patchCollection, patchFolder, useStore } from "@/store";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

export function CollectionDialog({ id }: { id: string }) {
  const collections = useStore((st) => st.collections);
  const [view, setView] = useState("auth");
  const collection = collections.find((c) => c.id === id);
  const item = collection ? null : find(collections, id)?.item;
  const folder = item?.kind === "folder" ? item : null;
  const parent = folder ? effectiveAuth(collections, id, { ...folder.auth, mode: "inherit" }) : null;

  return (
    <Shell title={collection?.name ?? folder?.name ?? "Not found"} description={collection ? "Collection settings, shared by every request inside." : "Folder authorization, used by requests that inherit it."} width={600} tall>
      {collection && (
        <div className={s.bar}><SegmentedControl label="Section" value={view} onValueChange={setView} options={[{ value: "auth", label: "Authorization" }, { value: "variables", label: "Variables" }]} /></div>
      )}
      <div className={s.scroll}>
        {collection && view === "auth" && <AuthForm auth={collection.auth} allowInherit={false} onChange={(auth) => patchCollection(id, { auth })} />}
        {collection && view === "variables" && (
          <>
            <p className={s.muted}>The active environment wins when it defines the same name.</p>
            <KeyValueTable label="Variables" rows={collection.variables} allowSecret onChange={(variables) => patchCollection(id, { variables })} />
          </>
        )}
        {folder && <AuthForm auth={folder.auth} allowInherit inheritedFrom={parent!.from ?? undefined} inheritedMode={parent!.from ? parent!.auth.mode : undefined} onChange={(auth) => patchFolder(id, { auth })} />}
        {!collection && !folder && <p className={s.muted}>This item no longer exists. Close the dialog and pick another.</p>}
      </div>
    </Shell>
  );
}
