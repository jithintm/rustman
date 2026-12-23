// Keeps collections and their folders in step. The merging is done in crates/engine/src/folder.rs.
import { api, pickFolder } from "./api";
import * as tree from "./lib/tree";
import { addCollection, adopt, flush, leaving, notify, patchCollection, useStore } from "./store";
import type { Collection, Item, Synced } from "./types";

const get = useStore.getState;
/** What each collection and its folder were after the last look, so nothing is done when neither has changed. */
const seen = new Map<string, { collection: Collection; stamp: string }>(), told = new Map<string, string[]>();
const current = (id: string) => get().collections.find((c) => c.id === id);
const problem = (id: string, text: string | null) => useStore.setState((s) => {
  const { [id]: _, ...rest } = s.folderProblems;
  return { folderProblems: text === null ? rest : { ...rest, [id]: text } };
});

/** Items of `before` that `after` lacks, without those inside a folder that is gone itself. */
function lost(before: Collection, after: Collection): { item: Item; homes: string[] }[] {
  const walk = (items: Item[], homes: string[]): { item: Item; homes: string[] }[] => items.flatMap((item) => (!tree.find([after], item.id) ? [{ item, homes }] : item.kind === "folder" ? walk(item.items, [...homes, item.id]) : []));
  return walk(before.items, [before.id]);
}
function tell(before: Collection, { collection, notes, removed }: Synced) {
  const fresh = notes.filter((n) => !told.get(before.id)?.includes(n));
  told.set(before.id, notes);
  if (fresh.length) notify(`Folder of ${collection.name}`, fresh.join(" "));
  if (!removed.length) return;
  const gone = lost(before, collection);
  notify(`Deleted in the folder: ${removed.slice(0, 3).join(", ")}${removed.length > 3 ? ` and ${removed.length - 3} more` : ""}`, undefined, () => {
    // New ids, or the next sync would take them for the ones that were deleted.
    for (const { item, homes } of gone) {
      const now = get().collections, home = [...homes].reverse().find((h) => now.some((c) => c.id === h) || tree.find(now, h));
      if (home) useStore.setState({ collections: tree.insert(now, home, tree.clone(item)) });
    }
  });
}

/** `stamp` is from before, so a file written meanwhile is noticed next time. True when it has to be done again, because something was edited meanwhile. */
async function syncOne(id: string, stamp: string): Promise<boolean> {
  const before = current(id);
  if (!before?.folder) return false;
  try {
    const done = await api.folderSync(before), now = current(id);
    if (!now?.folder) return false;
    if (now !== before && done.changed) return true;
    if (done.changed) adopt(before, done.collection);
    problem(id, null);
    tell(before, done);
    // Taking something in is settled by the next sync, so that one has to follow.
    if (done.changed || now !== before) return true;
    seen.set(id, { collection: before, stamp });
    return false;
  } catch (e) {
    const text = String(e);
    if (text.includes("Trying again")) return true;
    seen.set(id, { collection: before, stamp });
    if (get().folderProblems[id] !== text) notify(`${before.name} is not in step with its folder`, text);
    problem(id, text);
    return false;
  }
}

let busy: Promise<void> | null = null, soon: ReturnType<typeof setTimeout> | undefined;
async function look() {
  for (let round = 0; round < 4; round++) {
    const all = get().collections.filter((c) => c.folder);
    if (!get().loaded || !all.length) return;
    const stamps = await api.folderStamps(all.map((c) => c.folder!));
    const due = all.map((c, i) => ({ id: c.id, stamp: stamps[i] })).filter((_, i) => seen.get(all[i].id)?.stamp !== stamps[i] || seen.get(all[i].id)?.collection !== current(all[i].id));
    if (!due.length) return;
    // Our own file first: files newer than it would look like someone else's edits after a crash.
    if (await flush()) return;
    let again = false;
    for (const d of due) again = (await syncOne(d.id, d.stamp)) || again;
    if (!again) return;
  }
}
/** Never two at a time. */
export const syncFolders = (): Promise<void> => (busy ??= look().catch(() => {}).finally(() => { busy = null; }));

export function watchFolders(): () => void {
  const later = () => { clearTimeout(soon); soon = setTimeout(() => void syncFolders(), 800); };
  const off = useStore.subscribe((now, before) => { if (now.collections !== before.collections || now.loaded !== before.loaded) later(); });
  const timer = setInterval(() => { if (document.visibilityState === "visible") void syncFolders(); }, 4000);
  window.addEventListener("focus", later);
  leaving.run = async () => { await busy; await syncFolders(); };
  later();
  return () => { off(); clearInterval(timer); clearTimeout(soon); window.removeEventListener("focus", later); };
}

/** Asks where, and makes a folder there for the collection. */
export async function startFolder(id: string) {
  const parent = await pickFolder(), collection = current(id);
  if (!parent || !collection) return;
  await busy;
  const { folder } = (await api.folderStart(collection, parent)).collection;
  // Only the place is taken over: the collection may have been edited meanwhile.
  patchCollection(id, { folder });
  notify(`${collection.name} is now kept as files`, `${folder}. Changes on either side show up on the other.`);
}
export async function stopFolder(id: string) {
  const folder = current(id)?.folder;
  patchCollection(id, { folder: null });
  await busy;
  seen.delete(id); told.delete(id); problem(id, null);
  await api.folderStop(id);
  notify("The folder is no longer used", `Its files stay in ${folder}.`);
}
/** Adds a collection someone keeps as files. True when there is one to show. */
export async function openFolder(): Promise<boolean> {
  const path = await pickFolder();
  if (!path) return false;
  const using = get().collections.find((c) => c.folder === path);
  if (using) { notify(`${using.name} already uses this folder`); return true; }
  await busy;
  const before = get().collections, { collection, notes } = await api.folderOpen(path, before), mine = before.find((c) => c.id === collection.id);
  // One we have already joins the folder.
  if (mine) adopt(mine, collection); else addCollection(collection);
  notify(`Opened ${collection.name}`, notes.join(" ") || "Passwords and tokens are not in the files, so type in your own.");
  return true;
}
