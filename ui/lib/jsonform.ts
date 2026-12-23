/**
 * Reads a JSON body as a form and changes it one value at a time.
 * The text stays the truth: an edit only replaces the characters of that value, so comments, spacing, {{variables}} and long numbers elsewhere are kept.
 */
export type Kind = "text" | "number" | "boolean" | "null" | "group" | "list" | "variable";
export interface Node { kind: Kind; from: number; to: number; /** Text: decoded. Number, boolean, variable: as written. */ value: string; children: Child[] }
export interface Child { key: string; /** Where the name is written, quotes included. Zero for list items. */ keyFrom: number; keyTo: number; node: Node }

export const MAX_NODES = 1500;
const NUMBER = /-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/y, STRING = /"(?:[^"\\\n\r]|\\.)*"/y, VARIABLE = /\{\{[^{}\n]*\}\}/y, WORD = /true|false|null/y;
export const isNumber = (text: string) => /^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/.test(text) || /^\{\{[^{}\n]+\}\}$/.test(text);

/** Skips spaces and comments. */
function gap(text: string, at: number): number {
  for (;;) {
    if (/\s/.test(text[at] ?? "")) at++;
    else if (text.startsWith("//", at)) { const end = text.indexOf("\n", at); at = end < 0 ? text.length : end; }
    else if (text.startsWith("/*", at)) { const end = text.indexOf("*/", at + 2); if (end < 0) throw new Error("A comment is not closed"); at = end + 2; }
    else return at;
  }
}
/** Null for an empty body. Throws when the text is not JSON, comments and trailing commas aside. */
export function parse(text: string): Node | null {
  let at = gap(text, 0), count = 0;
  if (at >= text.length) return null;
  const line = () => text.slice(0, at).split("\n").length;
  const match = (re: RegExp) => { re.lastIndex = at; const m = re.exec(text); if (m) at = re.lastIndex; return m?.[0]; };
  const fail = (what: string): never => { throw new Error(`${what} on line ${line()}`); };
  const quoted = () => { const from = at, raw = match(STRING); if (raw === undefined) return fail("Expected text in quotes"); try { return { from, to: at, value: JSON.parse(raw) as string }; } catch { at = from; return fail("This text cannot be read"); } };
  const value = (depth: number): Node => {
    if (++count > MAX_NODES) throw new Error(`This is too long for a form, which shows up to ${MAX_NODES} values`);
    if (depth > 40) throw new Error("This is nested too deep for a form");
    const from = at, leaf = (kind: Kind, v: string): Node => ({ kind, from, to: at, value: v, children: [] });
    if (text[at] === '"') return leaf("text", quoted().value);
    const variable = match(VARIABLE);
    if (variable !== undefined) return leaf("variable", variable);
    if (text[at] === "{" || text[at] === "[") {
      const group = text[at] === "{", close = group ? "}" : "]", children: Child[] = [];
      at = gap(text, at + 1);
      while (text[at] !== close) {
        let key = "", keyFrom = 0, keyTo = 0;
        if (group) {
          ({ value: key, from: keyFrom, to: keyTo } = quoted());
          at = gap(text, at);
          if (text[at] !== ":") fail("Expected :");
          at = gap(text, at + 1);
        }
        children.push({ key, keyFrom, keyTo, node: value(depth + 1) });
        at = gap(text, at);
        if (text[at] === ",") at = gap(text, at + 1);
        else if (text[at] !== close) fail(at >= text.length ? `Missing ${close}` : "Expected a comma");
      }
      at++;
      return { kind: group ? "group" : "list", from, to: at, value: "", children };
    }
    const number = match(NUMBER);
    if (number !== undefined) return leaf("number", number);
    const word = match(WORD);
    if (word !== undefined) return leaf(word === "null" ? "null" : "boolean", word);
    return fail("Expected a value");
  };
  const root = value(0);
  at = gap(text, at);
  if (at < text.length) fail("There is more text after the end");
  return root;
}

const splice = (text: string, from: number, to: number, put: string) => text.slice(0, from) + put + text.slice(to);
export const setValue = (text: string, node: Node, literal: string) => splice(text, node.from, node.to, literal);
export const setKey = (text: string, child: Child, key: string) => splice(text, child.keyFrom, child.keyTo, JSON.stringify(key));

/** The indentation of the line a position is on. */
const indentAt = (text: string, at: number) => /^[ \t]*/.exec(text.slice(text.lastIndexOf("\n", at - 1) + 1))![0];
/** A name no other field in the group has. */
export function freeKey(group: Node, base = "field"): string {
  const used = new Set(group.children.map((c) => c.key));
  let key = base;
  for (let n = 2; used.has(key); n++) key = `${base}${n}`;
  return key;
}
/** Adds at the end of a group or list. `key` is ignored for lists. */
export function add(text: string, parent: Node, literal: string, key = ""): string {
  const outer = indentAt(text, parent.from), inner = `${outer}  `, last = parent.children.at(-1);
  const item = (parent.kind === "group" ? `${JSON.stringify(key)}: ` : "") + literal.replace(/\n/g, `\n${last && !text.slice(parent.from, parent.to).includes("\n") ? "" : inner}`);
  if (!last) {
    // Anything between the brackets is a comment, which stays.
    const inside = text.slice(parent.from + 1, parent.to - 1).trimEnd();
    return splice(text, parent.from + 1, parent.to - 1, `${inside}\n${inner}${item}\n${outer}`);
  }
  const start = parent.kind === "group" ? last.keyFrom : last.node.from, multiline = text.slice(parent.from, start).includes("\n");
  // A trailing comma already separates the two.
  const comma = gap(text, last.node.to), after = text[comma] === "," ? comma + 1 : last.node.to;
  return splice(text, after, after, `${after === last.node.to ? "," : ""}${multiline ? `\n${indentAt(text, start)}` : " "}${item}`);
}
export function remove(text: string, parent: Node, index: number): string {
  const { children, kind } = parent, start = (c: Child) => (kind === "group" ? c.keyFrom : c.node.from), child = children[index], next = children[index + 1], before = children[index - 1];
  if (next) {
    // From here to the next one, unless a comment in between belongs to the next.
    const comma = gap(text, child.node.to) + 1, between = text.slice(comma, start(next)), comment = between.search(/\/[/*]/);
    const sameLine = comment >= 0 && !between.slice(0, comment).includes("\n");
    if (comment < 0) return splice(text, start(child), start(next), "");
    if (!sameLine) return splice(text, start(child), comma + comment, "");
    // A comment on the same line is about the removed value.
    const end = between.startsWith("//", comment) ? between.indexOf("\n", comment) : between.indexOf("*/", comment) + 2;
    return splice(text, start(child), gapSpaces(text, comma + end), "");
  }
  if (!before) return splice(text, start(child), trailing(text, child.node.to), "");
  const comma = gap(text, before.node.to);
  // The comma before goes too. A comment after it, about the value before, stays.
  const lead = text.slice(comma + 1, start(child)), kept = lead.trim() ? lead.trimEnd() : "";
  return splice(text, comma, trailing(text, child.node.to), kept);
}
const gapSpaces = (text: string, at: number) => { while (/\s/.test(text[at] ?? "")) at++; return at; };
const trailing = (text: string, at: number) => { const comma = gap(text, at); return text[comma] === "," ? comma + 1 : at; };

export const BLANK: Record<Kind, string> = { text: '""', number: "0", boolean: "false", null: "null", group: "{}", list: "[]", variable: "{{name}}" };
/** The same shape with nothing filled in, for the next item of a list. */
export function blankLike(node: Node): string {
  if (node.kind !== "group") return BLANK[node.kind === "variable" ? "text" : node.kind];
  if (!node.children.length) return "{}";
  return `{\n${node.children.map((c) => `  ${JSON.stringify(c.key)}: ${blankLike(c.node).replace(/\n/g, "\n  ")}`).join(",\n")}\n}`;
}
/** Turns a value into another kind, keeping what it says when that makes sense. */
export function convert(node: Node, kind: Kind): string {
  if (kind === "text") return node.kind === "group" || node.kind === "list" || node.kind === "null" ? '""' : JSON.stringify(node.value);
  if (kind === "number" && isNumber(node.value.trim())) return node.value.trim();
  if (kind === "boolean") return /^(true|1|yes)$/i.test(node.value.trim()) ? "true" : "false";
  return BLANK[kind];
}
