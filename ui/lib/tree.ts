// Pure functions over the collection tree. Everything is addressed by id, never by index or name.
import type { Auth, Collection, FolderItem, Item, Request, RequestItem } from "@/types";
import { uid } from "./make";

export interface Found { collection: Collection; /** Folders from the collection down, excluding the item. */ parents: FolderItem[]; item: Item }

export function find(collections: Collection[], id: string): Found | null {
  const walk = (collection: Collection, items: Item[], parents: FolderItem[]): Found | null => {
    for (const item of items) {
      if (item.id === id) return { collection, parents, item };
      if (item.kind === "folder") { const hit = walk(collection, item.items, [...parents, item]); if (hit) return hit; }
    }
    return null;
  };
  for (const c of collections) { const hit = walk(c, c.items, []); if (hit) return hit; }
  return null;
}
export function requests(items: Item[]): RequestItem[] {
  return items.flatMap((i) => (i.kind === "folder" ? requests(i.items) : [i]));
}
function mapItems(items: Item[], fn: (item: Item) => Item | null): Item[] {
  let changed = false;
  const out: Item[] = [];
  for (const item of items) {
    let next = fn(item);
    if (next && next.kind === "folder") { const inner = mapItems(next.items, fn); if (inner !== next.items) next = { ...next, items: inner }; }
    if (next !== item) changed = true;
    if (next) out.push(next);
  }
  return changed ? out : items;
}
export const mapTree = (collections: Collection[], fn: (item: Item) => Item | null) =>
  collections.map((c) => { const items = mapItems(c.items, fn); return items === c.items ? c : { ...c, items }; });
export const update = (collections: Collection[], id: string, patch: Partial<Request> | Partial<FolderItem>) =>
  mapTree(collections, (i) => (i.id === id ? ({ ...i, ...patch, id: i.id, kind: i.kind } as Item) : i));
export const remove = (collections: Collection[], id: string) => mapTree(collections, (i) => (i.id === id ? null : i));

/** Puts an item before the first of `before` that is still there, otherwise at the end. */
export function place<T extends { id: string }>(list: T[], item: T, before: string[]): T[] {
  const at = list.findIndex((i) => before.includes(i.id));
  return at < 0 ? [...list, item] : [...list.slice(0, at), item, ...list.slice(at)];
}
/** The ids after `id`. With `place` they put a removed item back where it was, even if its neighbours have gone. */
export const following = (list: { id: string }[], id: string) => list.slice(list.findIndex((i) => i.id === id) + 1).map((i) => i.id);
/** Adds to a collection or folder, before `beforeId` when given, otherwise at the end. */
export function insert(collections: Collection[], parentId: string, item: Item, beforeId: string | string[] = []): Collection[] {
  const put = (items: Item[]) => place(items, item, [beforeId].flat());
  return mapTree(collections, (i) => (i.id === parentId && i.kind === "folder" ? { ...i, items: put(i.items) } : i)).map((c) => (c.id === parentId ? { ...c, items: put(c.items) } : c));
}
/** Moves an item. Refuses to put a folder inside itself. */
export function move(collections: Collection[], id: string, parentId: string, beforeId?: string): Collection[] {
  const hit = find(collections, id);
  const target = collections.some((c) => c.id === parentId) || find(collections, parentId)?.item.kind === "folder";
  if (!hit || !target || id === parentId || id === beforeId) return collections;
  if (hit.item.kind === "folder" && find([{ ...hit.collection, items: hit.item.items }], parentId)) return collections;
  return insert(remove(collections, id), parentId, hit.item, beforeId);
}
export function clone(item: Item): Item {
  return item.kind === "folder" ? { ...item, id: uid(), items: item.items.map(clone) } : { ...structuredClone(item), id: uid() };
}
/** The auth a request really uses: its own, else the nearest folder's, else the collection's. */
export function effectiveAuth(collections: Collection[], savedId: string | null, own: Auth): { auth: Auth; from: string | null } {
  if (own.mode !== "inherit") return { auth: own, from: null };
  const hit = savedId ? find(collections, savedId) : null;
  for (const p of hit ? [...hit.parents].reverse() : []) if (p.auth.mode !== "inherit") return { auth: p.auth, from: p.name };
  if (hit && hit.collection.auth.mode !== "inherit") return { auth: hit.collection.auth, from: hit.collection.name };
  return { auth: { ...own, mode: "none" }, from: null };
}
