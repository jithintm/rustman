import { useEffect, useRef } from "react";
import { autocompletion, completionStatus, type CompletionContext, type CompletionSource } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { Compartment, EditorState } from "@codemirror/state";
import { drawSelection, EditorView, keymap, placeholder } from "@codemirror/view";
import { varExtension } from "@/shared/CodeEditor";
import type { ScopedVar } from "@/lib/vars";
import styles from "./Bar.module.css";

interface Props { value: string; hint: string; vars: Map<string, ScopedVar>; onChange: (value: string) => void; onEnter: () => void; onCurl: (text: string) => void }

/** Every transaction, drops and completions included, ends up on one line. */
const oneLine = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || tr.newDoc.lines === 1) return tr;
  const changes = [];
  for (let n = 1; n < tr.newDoc.lines; n++) { const end = tr.newDoc.line(n).to; changes.push({ from: end, to: end + 1 }); }
  return [tr, { changes, sequential: true }];
});

/** varExtension hands out a new source function on every lookup, which CodeMirror never matches to its results. One stable wrapper does. */
const complete: CompletionSource = (context: CompletionContext) => context.state.languageDataAt<CompletionSource>("autocomplete", context.pos)[0]?.(context) ?? null;

export function UrlField(props: Props) {
  const host = useRef<HTMLDivElement>(null), view = useRef<EditorView | null>(null), latest = useRef(props);
  latest.current = props;
  const vars = useRef(new Compartment()), hint = useRef(new Compartment());
  const varPart = () => varExtension(() => latest.current.vars);

  useEffect(() => {
    const v = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: latest.current.value,
        extensions: [
          history(), drawSelection(), autocompletion({ icons: false, override: [complete] }), oneLine,
          keymap.of([{ key: "Enter", run: (view) => { if (completionStatus(view.state) === "active") return false; latest.current.onEnter(); return true; } }, ...historyKeymap, ...defaultKeymap.filter((k) => k.key !== "Mod-Enter" && k.key !== "Enter")]),
          EditorView.contentAttributes.of({ "aria-label": "URL", spellcheck: "false", autocorrect: "off", autocapitalize: "off" }),
          EditorView.domEventHandlers({
            paste: (e) => {
              const text = e.clipboardData?.getData("text/plain") ?? "";
              if (!/^\s*curl\s/i.test(text)) return false;
              e.preventDefault();
              latest.current.onCurl(text);
              return true;
            },
          }),
          EditorView.updateListener.of((u) => { if (u.docChanged && u.state.doc.toString() !== latest.current.value) latest.current.onChange(u.state.doc.toString()); }),
          vars.current.of(varPart()), hint.current.of(placeholder(latest.current.hint)),
        ],
      }),
    });
    view.current = v;
    const focus = () => { v.focus(); v.dispatch({ selection: { anchor: 0, head: v.state.doc.length } }); };
    window.addEventListener("focus-url", focus);
    return () => { window.removeEventListener("focus-url", focus); v.destroy(); };
  }, []);

  useEffect(() => {
    const v = view.current;
    if (v && v.state.doc.toString() !== props.value) v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: props.value } });
  }, [props.value]);
  useEffect(() => view.current?.dispatch({ effects: vars.current.reconfigure(varPart()) }), [props.vars]);
  useEffect(() => view.current?.dispatch({ effects: hint.current.reconfigure(placeholder(props.hint)) }), [props.hint]);
  return <div ref={host} className={styles.editor} />;
}
