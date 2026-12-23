import { memo, useDeferredValue, useEffect, useMemo, useRef, useState, type CSSProperties, type DragEvent, type KeyboardEvent, type MouseEvent } from "react";
import { Add01Icon, ArrowRight01Icon, FileImportIcon, FolderSyncIcon, MoreHorizontalIcon } from "@hugeicons/core-free-icons";
import { api, pickSavePath } from "@/api";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { composing } from "@/shared/keys";
import { Method } from "@/shared/Method";
import { addCollection, addFolder, addRequest, duplicate, moveItem, notify, openSaved, removeAny, rename, setDialog, toggleCollapsed, useStore } from "@/store";
import type { Collection, RequestItem } from "@/types";
import { IconButton } from "./IconButton";
import { menuPoint, type MenuEntry, type OpenMenu } from "./Menu";
import { SearchInput } from "./SearchInput";
import { label, visibleRows, type Row } from "./tree-rows";
import styles from "./Sidebar.module.css";

/** Marks a collection that is also kept as files. */
function FolderMark({ id, path }: { id: string; path: string }) {
  const problem = useStore((s) => s.folderProblems[id]);
  return <span className={styles.folderMark} data-problem={problem ? true : undefined} role="img" aria-label={problem ? "Not in step with its folder" : "Kept as files"} title={problem ?? `Kept as files in ${path}`}><Icon icon={FolderSyncIcon} size={14} /></span>;
}

const expand = (id: string) => { if (useStore.getState().settings.collapsed[id]) toggleCollapsed(id); };

async function exportCollection(collection: Collection) {
  try {
    const path = await pickSavePath(`${collection.name.replace(/[/:]/g, "-") || "collection"}.postman_collection.json`);
    if (!path) return;
    await api.exportCollection(collection, path);
    notify("Exported collection", `${path}. Passwords, tokens and keys typed in as plain values were left blank.`);
  } catch (e) { notify("Could not export the collection", String(e)); }
}

function RenameInput({ name, done }: { name: string; done: (value: string | null, refocus: boolean) => void }) {
  const finished = useRef(false);
  const finish = (value: string | null, refocus: boolean) => { if (!finished.current) { finished.current = true; done(value, refocus); } };
  return (
    <input className={styles.rename} aria-label="Name" defaultValue={name} autoFocus spellCheck={false} onFocus={(e) => e.target.select()}
      onClick={(e) => e.stopPropagation()} onBlur={(e) => finish(e.target.value, false)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (composing(e)) return;
        if (e.key === "Enter") { e.preventDefault(); finish(e.currentTarget.value, true); }
        if (e.key === "Escape") { e.preventDefault(); finish(null, true); }
      }} />
  );
}

interface RowProps { node: Row["node"]; kind: Row["kind"]; level: number; open: boolean; pos: number; size: number; selected: boolean; tabbable: boolean; editing: boolean; renamed: (id: string, value: string | null, refocus: boolean) => void }
const TreeRow = memo(function TreeRow({ node, kind, level, open, pos, size, selected, tabbable, editing, renamed }: RowProps) {
  const name = label({ node, kind });
  return (
    <div className={styles.row} data-id={node.id} data-kind={kind} role="treeitem" aria-level={level} aria-posinset={pos} aria-setsize={size} aria-selected={selected}
      aria-expanded={kind === "request" ? undefined : open} tabIndex={tabbable ? 0 : -1} draggable={kind !== "collection" && !editing} style={{ "--depth": level - 1 } as CSSProperties} title={editing ? undefined : name}>
      {kind === "request" ? <Method request={node as RequestItem} /> : <span className={styles.caret} data-open={open || undefined}><Icon icon={ArrowRight01Icon} size={14} /></span>}
      {editing ? <RenameInput name={node.name} done={(value, refocus) => renamed(node.id, value, refocus)} /> : <span className={styles.truncate}>{name}</span>}
      {kind === "collection" && (node as Collection).folder && <FolderMark id={node.id} path={(node as Collection).folder!} />}
      {!editing && <button type="button" data-more className={styles.action} tabIndex={-1} aria-label={`Actions for ${name}`} aria-haspopup="menu"><Icon icon={MoreHorizontalIcon} size={14} /></button>}
    </div>
  );
});

export function Tree({ query, setQuery, openMenu }: { query: string; setQuery: (q: string) => void; openMenu: OpenMenu }) {
  const collections = useStore((s) => s.collections), collapsed = useStore((s) => s.settings.collapsed);
  const savedId = useStore((s) => s.tabs.find((t) => t.id === s.activeTabId)?.savedId ?? null);
  const search = useDeferredValue(query);
  const rows = useMemo(() => visibleRows(collections, collapsed, search), [collections, collapsed, search]);
  const [focusId, setFocusId] = useState<string | null>(null), [editing, setEditing] = useState<string | null>(null);
  const tree = useRef<HTMLDivElement>(null), dragged = useRef<Row | null>(null), marked = useRef<HTMLElement | null>(null);
  const tabbable = [focusId, savedId].find((id) => id && rows.some((r) => r.id === id)) ?? rows[0]?.id;

  const element = (id: string) => tree.current?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`);
  const focus = (id: string) => { setFocusId(id); element(id)?.focus(); };
  useEffect(() => { if (savedId) element(savedId)?.scrollIntoView({ block: "nearest" }); }, [savedId]);
  // A renamed row may have just been created out of view.
  useEffect(() => { if (editing) element(editing)?.scrollIntoView({ block: "nearest" }); }, [editing]);

  const renamed = useRef((id: string, value: string | null, refocus: boolean) => {
    if (value !== null) rename(id, value.trim());
    setEditing(null);
    if (refocus) requestAnimationFrame(() => element(id)?.focus());
  }).current;
  const startRename = (id: string) => { setFocusId(id); setEditing(id); };

  function newCollection() { setQuery(""); startRename(addCollection()); }
  function newFolder(parentId: string) { setQuery(""); expand(parentId); startRename(addFolder(parentId)); }
  function newRequest(parentId: string) { setQuery(""); expand(parentId); setFocusId(addRequest(parentId)); }
  function remove(row: Row) {
    const at = rows.indexOf(row), after = rows.slice(at + 1).find((r) => !r.path.includes(row.id)), next = after ?? rows[at - 1];
    removeAny(row.id);
    if (next) requestAnimationFrame(() => focus(next.id));
  }
  const activate = (row: Row) => { if (row.kind === "request") openSaved(row.id); else if (!search.trim()) toggleCollapsed(row.id); };

  function entries(row: Row): MenuEntry[] {
    const { id, kind } = row;
    const renameIt: MenuEntry = { label: "Rename", onSelect: () => startRename(id) };
    const del: MenuEntry = { label: "Delete", danger: true, onSelect: () => remove(row) };
    const copy: MenuEntry = { label: "Duplicate", onSelect: () => duplicate(id) };
    if (kind === "request") return [{ label: "Open", onSelect: () => openSaved(id) }, renameIt, copy, "separator", del];
    const create: MenuEntry[] = [{ label: "New request", onSelect: () => newRequest(id) }, { label: "New folder", onSelect: () => newFolder(id) }];
    const run = () => setDialog({ kind: "runner", targetId: id });
    if (kind === "folder") return [...create, { label: "Run folder", onSelect: run }, "separator", renameIt, copy, "separator", del];
    return [...create, { label: "Run all", onSelect: run }, "separator",
      { label: "Edit auth and variables", onSelect: () => setDialog({ kind: "collection", id }) },
      { label: (row.node as Collection).folder ? "Folder with its files" : "Keep as files in a folder", onSelect: () => setDialog({ kind: "collection", id, view: "files" }) }, renameIt,
      { label: "Export to Postman", onSelect: () => void exportCollection(row.node as Collection) }, "separator", del];
  }

  const rowAt = (target: EventTarget) => { const el = (target as Element).closest<HTMLElement>("[data-id]"); const row = el && rows.find((r) => r.id === el.dataset.id); return row ? { el: el!, row } : null; };

  function onKeyDown(e: KeyboardEvent) {
    const hit = rowAt(e.target);
    if (!hit || e.metaKey || e.ctrlKey || e.altKey || (e.target as Element).closest("[data-more]")) return;
    const { row, el } = hit, at = rows.indexOf(row), branch = row.kind !== "request";
    const go = (to: number) => { if (rows[to]) focus(rows[to].id); };
    const keys: Record<string, () => void> = {
      ArrowDown: () => go(at + 1), ArrowUp: () => go(at - 1), Home: () => go(0), End: () => go(rows.length - 1),
      ArrowRight: () => { if (branch && !row.open) toggleCollapsed(row.id); else if (branch && rows[at + 1]?.path.at(-1) === row.id) go(at + 1); },
      ArrowLeft: () => { if (branch && row.open && !search.trim()) toggleCollapsed(row.id); else if (row.path.length) focus(row.path.at(-1)!); },
      Enter: () => activate(row), " ": () => activate(row), F2: () => startRename(row.id), Delete: () => remove(row), Backspace: () => remove(row),
      ContextMenu: () => openMenu(el, entries(row)),
    };
    const run = e.shiftKey && e.key === "F10" ? keys.ContextMenu : keys[e.key];
    if (run) { e.preventDefault(); run(); }
  }
  function onContextMenu(e: MouseEvent) {
    const hit = rowAt(e.target);
    if (!hit) return;
    e.preventDefault(); setFocusId(hit.row.id);
    openMenu(menuPoint(e, hit.el), entries(hit.row));
  }

  /** Where a drop on this row would put the dragged item. */
  function dropAt(e: DragEvent) {
    const from = dragged.current, hit = rowAt(e.target);
    if (!from || !hit) return null;
    const { row, el } = hit;
    if (row.id === from.id || row.path.includes(from.id)) return null;
    const box = el.getBoundingClientRect(), y = (e.clientY - box.top) / box.height;
    const inside = (zone: "inside" | "after") => ({ el, zone, parentId: row.id, beforeId: zone === "after" ? (row.node as Collection).items[0]?.id : undefined });
    if (row.kind === "collection") return inside("inside");
    const parentId = row.path.at(-1)!;
    if (row.kind === "request") return y < 0.5 ? { el, zone: "before", parentId, beforeId: row.id } : { el, zone: "after", parentId, beforeId: row.nextId };
    if (y < 0.25) return { el, zone: "before", parentId, beforeId: row.id };
    if (y > 0.75) return row.open && (row.node as Collection).items.length ? inside("after") : { el, zone: "after", parentId, beforeId: row.nextId };
    return inside("inside");
  }
  function mark(el: HTMLElement | null, zone?: string) {
    if (marked.current && marked.current !== el) delete marked.current.dataset.drop;
    marked.current = el;
    if (el) el.dataset.drop = zone;
  }
  const endDrag = () => { dragged.current = null; mark(null); };

  return (
    <div className={styles.view}>
      <div className={styles.toolbar}>
        <SearchInput label="Search requests" value={query} onChange={setQuery} />
        <IconButton label="New collection" icon={Add01Icon} onClick={newCollection} />
        <IconButton label="Import (⌘O)" icon={FileImportIcon} onClick={() => setDialog({ kind: "import" })} />
      </div>
      {!rows.length ? (
        <div className={styles.empty}>
          {collections.length ? <><p>No requests match "{search.trim()}".</p><p>Try a name, URL or folder.</p></> : (
            <>
              <p>No collections yet. Create one, or import from Postman or cURL.</p>
              <div><Button size="sm" variant="secondary" onClick={newCollection}>Create collection</Button><Button size="sm" variant="ghost" onClick={() => setDialog({ kind: "import" })}>Import</Button></div>
            </>
          )}
        </div>
      ) : (
        <div ref={tree} className={styles.scroll} role="tree" aria-label="Collections" onKeyDown={onKeyDown} onContextMenu={onContextMenu}
          onClick={(e) => { const hit = rowAt(e.target), more = (e.target as Element).closest("[data-more]"); if (hit) { setFocusId(hit.row.id); if (more) openMenu(more, entries(hit.row)); else activate(hit.row); } }}
          onFocus={(e) => { const id = (e.target as HTMLElement).dataset.id; if (id) setFocusId(id); }}
          onDragStart={(e) => { const hit = rowAt(e.target); if (!hit) return; dragged.current = hit.row; e.dataTransfer.setData("text/plain", hit.row.id); e.dataTransfer.effectAllowed = "move"; }}
          onDragOver={(e) => { const to = dropAt(e); mark(to?.el ?? null, to?.zone); if (to) e.preventDefault(); }}
          onDragLeave={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) mark(null); }}
          onDrop={(e) => { e.preventDefault(); const to = dropAt(e), from = dragged.current; if (to && from) { moveItem(from.id, to.parentId, to.beforeId); if (to.zone === "inside") expand(to.parentId); } endDrag(); }}
          onDragEnd={endDrag}>
          {rows.map((r) => <TreeRow key={r.id} node={r.node} kind={r.kind} level={r.level} open={r.open} pos={r.pos} size={r.size} selected={r.id === savedId} tabbable={r.id === tabbable} editing={r.id === editing} renamed={renamed} />)}
        </div>
      )}
    </div>
  );
}
