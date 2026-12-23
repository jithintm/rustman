/** What a CSV file gave: the names from its first line, and one set of values per line after it. */
export interface Rows { file: string; names: string[]; rows: Record<string, string>[] }
/** Values without a name are left out. A short line has fewer. */
export function readRows(file: string, [head, ...lines]: string[][]): Rows {
  const names = head.map((n) => n.trim());
  return { file, names: [...new Set(names.filter(Boolean))], rows: lines.map((line) => Object.fromEntries(names.flatMap((n, i) => (n && line[i] !== undefined ? [[n, line[i]]] : [])))) };
}
