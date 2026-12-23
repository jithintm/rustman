import { autocompletion, closeBrackets, closeBracketsKeymap, completionKeymap, type CompletionContext } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyField, historyKeymap, indentWithTab } from "@codemirror/commands";
import { html } from "@codemirror/lang-html";
import { json } from "@codemirror/lang-json";
import { xml } from "@codemirror/lang-xml";
import { bracketMatching, foldGutter, foldKeymap, HighlightStyle, indentOnInput, syntaxHighlighting } from "@codemirror/language";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { Annotation, Compartment, EditorState, type Extension } from "@codemirror/state";
import { Decoration, drawSelection, EditorView, highlightActiveLine, keymap, lineNumbers, MatchDecorator, placeholder as hint, ViewPlugin, type DecorationSet, type ViewUpdate } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { graphql, updateSchema } from "cm6-graphql";
import type { GraphQLSchema } from "graphql";
import { useEffect, useRef } from "react";
import { BUILT_IN, type ScopedVar } from "@/lib/vars";

export type CodeLanguage = "json" | "xml" | "html" | "graphql" | "text";
export interface CodeEditorProps {
  value: string;
  /** Without this the editor is read-only (still selectable, searchable with Cmd+F, foldable). */
  onChange?: (value: string) => void;
  language?: CodeLanguage;
  label: string;
  placeholder?: string;
  wrap?: boolean;
  /** Names this editor, so its undo history and cursor survive being unmounted. */
  keep?: string;
  /** Highlights {{names}}, flags unknown ones, and completes them after "{{". */
  vars?: Map<string, ScopedVar>;
  /** For GraphQL: suggests its fields and marks the ones it lacks. */
  schema?: GraphQLSchema;
}

const colours = HighlightStyle.define([
  { tag: tags.propertyName, color: "var(--tone-sky)" }, { tag: [tags.string, tags.attributeValue], color: "var(--tone-green)" }, { tag: tags.number, color: "var(--tone-amber)" },
  { tag: [tags.bool, tags.null, tags.keyword, tags.typeName, tags.tagName], color: "var(--tone-violet)" }, { tag: tags.attributeName, color: "var(--tone-teal)" },
  { tag: tags.comment, color: "var(--text-muted)", fontStyle: "italic" }, { tag: tags.punctuation, color: "var(--text-secondary)" },
]);
const languages: Record<CodeLanguage, () => Extension> = { json, xml, html, graphql: () => graphql(), text: () => [] };

export function varExtension(vars: () => Map<string, ScopedVar>): Extension {
  const matcher = new MatchDecorator({
    regexp: /\{\{([^{}\n]+)\}\}/g,
    decoration: (m) => {
      const name = m[1].trim(), hit = vars().get(name), known = hit || BUILT_IN.includes(name);
      return Decoration.mark({ class: known ? "var" : "var unknown", attributes: { title: hit ? `${hit.secret ? "••••••" : hit.value}\nFrom ${hit.from}` : known ? "Filled in when sent" : "Not defined in this environment" } });
    },
  });
  // One stable source: CodeMirror drops completions whose source changes between lookups.
  const complete = (ctx: CompletionContext) => {
    const at = ctx.matchBefore(/\{\{\s*[\w$.-]*/);
    if (!at) return null;
    const close = ctx.state.sliceDoc(ctx.pos, ctx.pos + 2) === "}}" ? "" : "}}";
    return { from: at.from + at.text.search(/[^{\s]|$/), options: [...[...vars().values()].map((v) => ({ label: v.name, detail: v.secret ? "••••••" : v.value.slice(0, 40), apply: v.name + close })), ...BUILT_IN.map((name) => ({ label: name, detail: "built in", apply: name + close }))] };
  };
  const data = [{ autocomplete: complete }];
  return [
    ViewPlugin.fromClass(class {
      decorations: DecorationSet;
      constructor(view: EditorView) { this.decorations = matcher.createDeco(view); }
      update(u: ViewUpdate) { this.decorations = matcher.updateDeco(u, this.decorations); }
    }, { decorations: (v) => v.decorations }),
    EditorState.languageData.of(() => data),
  ];
}

const kept = new Map<string, { doc: string }>(), FIELDS = { history: historyField };
/** Marks a change that came from outside, which must not be reported back as an edit. */
const external = Annotation.define<boolean>();
/** CodeMirror uses \n inside, whatever the text came with. */
const lines = (text: string) => (text.includes("\r") ? text.replace(/\r\n?/g, "\n") : text);

/** Give it a `key` per tab: undo history and cursor then belong to that tab alone. */
export function CodeEditor({ value, onChange, language = "text", label, placeholder = "", wrap = true, keep, vars, schema }: CodeEditorProps) {
  const host = useRef<HTMLDivElement>(null), view = useRef<EditorView | null>(null);
  const latest = useRef({ onChange, vars, value }); latest.current = { onChange, vars, value };
  const parts = useRef({ language: new Compartment(), wrap: new Compartment(), vars: new Compartment() });
  const varPart = () => (latest.current.vars ? varExtension(() => latest.current.vars ?? new Map()) : []);
  const readOnly = !onChange;

  useEffect(() => {
    const p = parts.current;
    const doc = lines(value), before = keep ? kept.get(keep) : undefined, config = {
        extensions: [
          lineNumbers(), foldGutter(), drawSelection(), bracketMatching(), highlightSelectionMatches(), search({ top: true }), syntaxHighlighting(colours),
          readOnly ? [EditorState.readOnly.of(true), EditorView.editable.of(false), EditorView.contentAttributes.of({ tabindex: "0" })]
            : [history(), indentOnInput(), closeBrackets(), highlightActiveLine(), autocompletion({ icons: false }), hint(placeholder), keymap.of([...closeBracketsKeymap, ...completionKeymap, ...historyKeymap, indentWithTab])],
          // Cmd+Enter and Cmd+Shift+L belong to the menu.
          keymap.of([...searchKeymap.filter((k) => k.key !== "Mod-Shift-l"), ...foldKeymap, ...defaultKeymap.filter((k) => k.key !== "Mod-Enter")]),
          EditorView.contentAttributes.of({ "aria-label": label, spellcheck: "false", autocorrect: "off", autocapitalize: "off" }),
          EditorView.updateListener.of((u) => {
            if (!u.docChanged || u.transactions.some((t) => t.annotation(external))) return;
            const text = u.state.doc.toString();
            latest.current.onChange?.(latest.current.value.includes("\r\n") ? text.replace(/\n/g, "\r\n") : text);
          }),
          p.language.of(languages[language]()), p.wrap.of(wrap ? EditorView.lineWrapping : []), p.vars.of(varPart()),
        ],
      };
    const v = view.current = new EditorView({ parent: host.current!, state: before?.doc === doc ? EditorState.fromJSON(before, config, FIELDS) : EditorState.create({ ...config, doc }) });
    return () => { if (keep) { kept.delete(keep); kept.set(keep, v.state.toJSON(FIELDS)); if (kept.size > 60) kept.delete(kept.keys().next().value!); } v.destroy(); };
  }, [readOnly]);

  useEffect(() => {
    const v = view.current;
    if (v && v.state.doc.toString() !== lines(value)) v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: value }, annotations: external.of(true) });
  }, [value]);
  useEffect(() => view.current?.dispatch({ effects: parts.current.language.reconfigure(languages[language]()) }), [language]);
  useEffect(() => view.current?.dispatch({ effects: parts.current.wrap.reconfigure(wrap ? EditorView.lineWrapping : []) }), [wrap]);
  useEffect(() => view.current?.dispatch({ effects: parts.current.vars.reconfigure(varPart()) }), [vars]);
  useEffect(() => { if (view.current && language === "graphql") updateSchema(view.current, schema); }, [schema, language, readOnly]);
  return <div ref={host} className="code" />;
}
