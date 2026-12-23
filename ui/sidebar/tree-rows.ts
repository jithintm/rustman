import { title } from "@/lib/format";
import type { Collection, Item } from "@/types";

export interface Row {
  id: string; kind: "collection" | "folder" | "request"; node: Collection | Item; level: number; open: boolean;
  /** Ids from the collection down to the parent. */
  path: string[];
  /** The next sibling in the whole tree, so dropping "after" works while filtered. */
  nextId?: string;
  pos: number; size: number;
}
export const label = (row: Pick<Row, "kind" | "node">) => (row.kind === "request" ? title(row.node as { name: string; url: string }) : row.node.name || "Untitled");

/** The rows on screen, in order. A search opens every match without touching what is collapsed. */
export function visibleRows(collections: Collection[], collapsed: Record<string, boolean>, query: string): Row[] {
  const q = query.trim().toLowerCase(), has = (text: string) => text.toLowerCase().includes(q);
  const walk = (nodes: (Collection | Item)[], level: number, path: string[], all: boolean): Row[] => {
    const shown = nodes.flatMap((node, at) => {
      const kind = "kind" in node ? node.kind : "collection";
      const self = !q || all || has(node.name) || (kind === "request" && has((node as { url: string }).url));
      if (kind === "request") return self ? [{ node, kind, at, children: [] as Row[], open: false }] : [];
      const open = q ? true : !collapsed[node.id];
      const children = open ? walk((node as Collection).items, level + 1, [...path, node.id], all || (!!q && has(node.name))) : [];
      return self || children.length ? [{ node, kind, at, children, open }] : [];
    });
    return shown.flatMap(({ node, kind, at, children, open }, i) => [{ id: node.id, kind, node, level, open, path, nextId: nodes[at + 1]?.id, pos: i + 1, size: shown.length } as Row, ...children]);
  };
  return walk(collections, 1, [], false);
}
