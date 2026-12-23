import type { KeyValue } from "@/types";
import { row } from "./make";

// The address box shows the enabled params as a query string. They are stored only as rows, so nothing is sent twice.

/** Escapes what would end or change a query part. Variables and `%XX` stay as they are. */
const part = (text: string, more = "") => text.split(/(\{\{.*?\}\})/).map((t, i) => (i % 2 ? t : t.replace(/[&#+\s=]/g, (c) => (c === "=" && !more ? c : encodeURIComponent(c))))).join("");
const shown = (r: KeyValue) => r.enabled && !!r.key && !r.secret;
const write = (r: KeyValue) => `${part(r.key, "=")}=${part(r.value)}`;

/** Cuts a URL into the part before the query, the query pieces and the fragment. */
function cut(url: string) {
  const hash = url.indexOf("#"), end = hash < 0 ? url.length : hash, mark = url.slice(0, end).indexOf("?");
  if (mark < 0) return { base: url.slice(0, end), pieces: [], hash: url.slice(end) };
  return { base: url.slice(0, mark), pieces: url.slice(mark + 1, end).split("&").filter(Boolean), hash: url.slice(end) };
}
const glue = (base: string, pieces: string[], hash: string) => base + (pieces.length ? `?${pieces.join("&")}` : "") + hash;
// "flag" without "=" cannot be a row: it would be sent as "flag=".
const isPair = (piece: string) => piece.indexOf("=") > 0;
function read(piece: string): [string, string] {
  const at = piece.indexOf("="), text = (s: string) => s.replace(/\+/g, " ");
  return [text(piece.slice(0, at)), text(piece.slice(at + 1))];
}

/** The URL with its params, as shown in the address box. */
export function joinQuery(url: string, params: KeyValue[]): string {
  const { base, pieces, hash } = cut(url), rows = params.filter(shown).map(write);
  return rows.length ? glue(base, [...pieces, ...rows], hash) : url;
}

/** Turns an edited address back into a URL and rows. Rows that are off, secret or unfinished are not in the address, so they stay. */
export function splitQuery(text: string, params: KeyValue[]): { url: string; params: KeyValue[] } {
  const { base, pieces, hash } = cut(text), pairs = pieces.filter(isPair), left = params.filter(shown);
  const take = (test: (r: KeyValue) => boolean) => { const i = left.findIndex(test); return i < 0 ? undefined : left.splice(i, 1)[0]; };
  // Unchanged rows first, then rows with the same name, then any other, so an edit keeps its row.
  const found: (KeyValue | undefined)[] = pairs.map((p) => take((r) => write(r) === p));
  pairs.forEach((p, i) => { const [key, value] = read(p); if (!found[i]) { const old = take((r) => r.key === key); if (old) found[i] = { ...old, value }; } });
  pairs.forEach((p, i) => { const [key, value] = read(p); found[i] ??= left.length ? { ...left.shift()!, key, value } : row(key, value); });
  const next = found as KeyValue[];
  params.forEach((r, i) => { if (!shown(r)) next.splice(Math.min(i, next.length), 0, r); });
  const same = next.length === params.length && next.every((r, i) => r === params[i]);
  return { url: glue(base, pieces.filter((p) => !isPair(p)), hash), params: same ? params : next };
}

/** Moves pairs still written in a stored URL into rows, ahead of the others, the order they are sent in. */
export function pullQuery(url: string, params: KeyValue[]): { url: string; params: KeyValue[] } {
  const { base, pieces, hash } = cut(url), pairs = pieces.filter(isPair);
  if (!pairs.length) return { url, params };
  return { url: glue(base, pieces.filter((p) => !isPair(p)), hash), params: [...pairs.map((p) => row(...read(p))), ...params] };
}
