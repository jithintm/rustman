import { useEffect, useState } from "react";
import { Copy01Icon, Tick02Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { Switch } from "@/components/arc/switch/switch";
import { api } from "@/api";
import { CodeEditor } from "@/shared/CodeEditor";
import { origin, prepare, scopeFor, useActiveTab } from "@/store";
import s from "./dialogs.module.css";
import { redact } from "./redact";
import { Shell } from "./Shell";

const LANGUAGES = [{ value: "curl", label: "cURL" }, { value: "python", label: "Python" }, { value: "javascript", label: "JavaScript" }, { value: "go", label: "Go" }, { value: "rust", label: "Rust" }];
let lastLanguage = "curl";

export function CodeDialog() {
  const tab = useActiveTab();
  const [lang, setLang] = useState(lastLanguage), [show, setShow] = useState(false), [copied, setCopied] = useState("");
  const [result, setResult] = useState<{ code: string; error: string }>({ code: "", error: "" });
  const http = tab?.request.protocol === "http";

  useEffect(() => {
    if (!tab || !http) return;
    let stale = false;
    setResult({ code: "", error: "" }); setCopied("");
    let { request, vars } = prepare(tab.request, origin(tab));
    if (!show) ({ request, vars } = redact(request, vars, new Set([...scopeFor(origin(tab)).values()].filter((v) => v.secret).map((v) => v.name))));
    api.codegen(request, vars, lang).then((code) => !stale && setResult({ code, error: "" }), (e) => !stale && setResult({ code: "", error: String(e) }));
    return () => { stale = true; };
  }, [tab?.request, tab?.savedId, lang, show]);

  const copy = () => navigator.clipboard.writeText(result.code).then(() => { setCopied("Copied"); setTimeout(() => setCopied(""), 2000); }, () => setCopied("Could not copy. Select the code and press Cmd+C."));

  return (
    <Shell title="Generate code" width={720} tall>
      {!http ? <div className={s.empty}><p>Code can be generated for HTTP requests only. Switch to an HTTP tab and try again.</p></div> : (
        <>
          <div className={s.bar}>
            <SegmentedControl label="Language" value={lang} options={LANGUAGES} onValueChange={(v) => { lastLanguage = v; setLang(v); }} />
            <span className={s.grow} />
            <Switch label="Show secrets" checked={show} onCheckedChange={setShow} />
          </div>
          {result.error ? <div className={s.empty} role="alert"><p>Could not generate code. {result.error}</p></div>
            : <div className={s.editor}><CodeEditor value={result.code} label="Generated code" /></div>}
          <div className={s.footer}>
            <p className={`${s.grow} ${show ? s.warn : s.muted}`} role="status">{copied || (show ? "Copied code will contain your credentials." : "Secrets are replaced with placeholders.")}</p>
            <Button size="sm" disabled={!result.code} onClick={() => void copy()}><Icon icon={copied === "Copied" ? Tick02Icon : Copy01Icon} size={14} />{copied === "Copied" ? "Copied" : "Copy code"}</Button>
          </div>
        </>
      )}
    </Shell>
  );
}
