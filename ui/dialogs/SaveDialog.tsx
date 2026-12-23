import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { Folder01Icon, LibraryIcon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { find } from "@/lib/tree";
import { title } from "@/lib/format";
import { addCollection, addFolder, notify, rename, saveTabAs, setDialog, useStore } from "@/store";
import { composing } from "@/shared/keys";
import type { Collection, Item } from "@/types";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

interface Node { id: string; name: string; depth: number }
const flatten = (collections: Collection[]): Node[] => {
  const walk = (items: Item[], depth: number): Node[] => items.flatMap((i) => (i.kind === "folder" ? [{ id: i.id, name: i.name, depth }, ...walk(i.items, depth + 1)] : []));
  return collections.flatMap((c) => [{ id: c.id, name: c.name, depth: 0 }, ...walk(c.items, 1)]);
};
let lastDestination = "";

export function SaveDialog({ tabId }: { tabId: string }) {
  const tab = useStore((st) => st.tabs.find((t) => t.id === tabId)), collections = useStore((st) => st.collections);
  const nodes = flatten(collections);
  const [name, setName] = useState(() => (tab ? title(tab.request) : ""));
  const [picked, setPicked] = useState(() => {
    const own = tab?.savedId ? find(collections, tab.savedId) : null;
    return own ? (own.parents.at(-1)?.id ?? own.collection.id) : lastDestination;
  });
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);
  const target = nodes.some((n) => n.id === picked) ? picked : (nodes[0]?.id ?? "");
  const nameBox = useRef<HTMLInputElement>(null), tree = useRef<HTMLUListElement>(null);
  useEffect(() => { nameBox.current?.select(); }, []);
  useEffect(() => { tree.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" }); }, [target, nodes.length]);

  const valid = !!tab && !!name.trim() && !!target;
  const save = (e?: FormEvent) => {
    e?.preventDefault();
    if (!valid) return;
    lastDestination = target;
    saveTabAs(tabId, target, name.trim());
    setDialog(null);
    notify(`Saved to ${nodes.find((n) => n.id === target)!.name}`);
  };
  const create = (id: string) => { setPicked(id); setRenaming({ id, name: "" }); };
  // Only the keyboard sends focus back to the row. After a blur it has already gone where the user wanted it.
  const finish = (commit: boolean, row?: HTMLElement | null) => {
    if (renaming && commit) rename(renaming.id, renaming.name.trim());
    setRenaming(null);
    if (row) requestAnimationFrame(() => row.focus());
  };
  const keys = (e: KeyboardEvent) => {
    if (renaming) return;
    const at = nodes.findIndex((n) => n.id === target);
    const next = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: nodes.length - 1 }[e.key];
    if (e.key === "Enter") { e.preventDefault(); return save(); }
    if (next === undefined || !nodes[next]) return;
    e.preventDefault();
    setPicked(nodes[next].id);
    (tree.current?.children[next] as HTMLElement).focus();
  };

  return (
    <Shell title="Save request" width={460} tall focus={nameBox}>
      <form className={s.main} onSubmit={save}>
        <div className={s.bar}>
          <label htmlFor="save-name">Name</label>
          <input id="save-name" ref={nameBox} className={`${s.input} ${s.grow}`} value={name} onChange={(e) => setName(e.target.value)} />
        </div>
        <div className={s.scroll}>
          {nodes.length === 0 ? <div className={s.empty}><p>Create a collection to save this request in.</p></div> : (
            <ul ref={tree} className={s.list} role="tree" aria-label="Destination" onKeyDown={keys}>
              {nodes.map((n) => (
                <li key={n.id} className={s.row} role="treeitem" aria-level={n.depth + 1} aria-selected={n.id === target} tabIndex={n.id === target ? 0 : -1} style={{ paddingLeft: 8 + n.depth * 16 }} onClick={() => setPicked(n.id)}>
                  <Icon icon={n.depth ? Folder01Icon : LibraryIcon} size={14} />
                  {renaming?.id === n.id
                    ? <input autoFocus data-keeps-escape className={s.input} style={{ height: 24 }} aria-label={n.depth ? "Folder name" : "Collection name"} placeholder={n.name} value={renaming.name}
                        onChange={(e) => setRenaming({ id: n.id, name: e.target.value })} onBlur={() => finish(true)}
                        onKeyDown={(e) => { if (composing(e)) return; if (e.key === "Enter" || e.key === "Escape") { e.preventDefault(); e.stopPropagation(); finish(e.key === "Enter", e.currentTarget.closest("li")); } }} />
                    : <span className={s.truncate}>{n.name}</span>}
                </li>
              ))}
            </ul>
          )}
        </div>
        <div className={s.footer}>
          <Button type="button" size="sm" variant="ghost" onClick={() => create(addCollection())}>New collection</Button>
          <Button type="button" size="sm" variant="ghost" disabled={!target} onClick={() => create(addFolder(target))}>New folder</Button>
          <span className={s.grow} />
          <Button type="button" size="sm" variant="secondary" onClick={() => setDialog(null)}>Cancel</Button>
          <Button type="submit" size="sm" disabled={!valid}>Save</Button>
        </div>
      </form>
    </Shell>
  );
}
