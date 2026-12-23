import { useState, type KeyboardEvent } from "react";
import { Add01Icon, Copy02Icon, Delete02Icon, PencilEdit02Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { Tooltip } from "@/components/arc/tooltip/tooltip";
import { api, pickFiles } from "@/api";
import { environment, uid } from "@/lib/make";
import { KeyValueTable } from "@/request/KeyValueTable";
import { composing } from "@/shared/keys";
import { addEnvironment, patchEnvironment, removeEnvironment, setActiveEnv, useStore } from "@/store";
import type { Environment } from "@/types";
import s from "./dialogs.module.css";
import { useProtection } from "./protection";
import { Shell } from "./Shell";

const repeated = (names: string[]) => [...new Set(names.filter((n, i) => n && names.indexOf(n) !== i))];

export function EnvironmentsDialog({ id }: { id?: string }) {
  const environments = useStore((st) => st.environments), activeId = useStore((st) => st.activeEnvId);
  const protection = useProtection();
  const [picked, setPicked] = useState(id ?? activeId ?? "");
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);
  const [imported, setImported] = useState<{ text: string; bad: boolean } | null>(null);
  const env = environments.find((e) => e.id === picked) ?? environments[0];
  const names = environments.map((e) => e.name.trim());
  const problems = env ? [
    !env.name.trim() && "This environment has no name.",
    repeated(names).includes(env.name.trim()) && `Another environment is also named ${env.name.trim()}.`,
    ...repeated(env.variables.map((v) => v.key.trim())).map((n) => `${n} is defined more than once. The last enabled one is used.`),
  ].filter(Boolean) as string[] : [];

  const add = () => { const next = environment(); addEnvironment(next); setPicked(next.id); setRenaming({ id: next.id, name: next.name }); };
  const duplicate = (from: Environment) => {
    const copy = { id: uid(), name: `${from.name} copy`, variables: from.variables.map((v) => ({ ...v, id: uid() })) };
    addEnvironment(copy); setPicked(copy.id);
  };
  const importEnv = async () => {
    const [path] = await pickFiles();
    if (!path) return;
    try {
      const result = await api.importFile(path);
      if (!result.environments.length) return setImported({ text: "No variables were found in that file. Choose a .env file and try again.", bad: true });
      result.environments.forEach((e) => addEnvironment(e));
      setPicked(result.environments[0].id);
      setImported({ text: [`Imported ${result.environments.map((e) => e.name).join(", ")}.`, ...result.warnings].join(" "), bad: result.warnings.length > 0 });
    } catch (e) { setImported({ text: String(e), bad: true }); }
  };
  const finish = (commit: boolean, row?: HTMLElement | null) => {
    if (renaming && commit) patchEnvironment(renaming.id, { name: renaming.name.trim() });
    setRenaming(null);
    if (row) requestAnimationFrame(() => row.querySelector("button")?.focus());
  };
  const keys = (e: KeyboardEvent<HTMLUListElement>) => {
    if (renaming || !env) return;
    if (e.key === "F2") { e.preventDefault(); return setRenaming({ id: env.id, name: env.name }); }
    const at = environments.indexOf(env) + ({ ArrowUp: -1, ArrowDown: 1 }[e.key] ?? 0);
    if ((e.key !== "ArrowUp" && e.key !== "ArrowDown") || !environments[at]) return;
    e.preventDefault();
    setPicked(environments[at].id);
    e.currentTarget.children[at].querySelector("button")?.focus();
  };

  return (
    <Shell title="Environments" width={820} tall>
      <div className={s.split}>
        <div className={s.side}>
          <ul className={s.list} aria-label="Environments" onKeyDown={keys}>
            {environments.map((e) => (
              <li key={e.id} className={s.row} data-selected={e.id === env?.id}>
                {renaming?.id === e.id ? (
                  <input autoFocus data-keeps-escape className={s.input} style={{ height: 24 }} aria-label="Environment name" value={renaming.name} onFocus={(x) => x.target.select()}
                    onChange={(x) => setRenaming({ id: e.id, name: x.target.value })} onBlur={() => finish(true)}
                    onKeyDown={(x) => { if (composing(x)) return; if (x.key === "Enter" || x.key === "Escape") { x.preventDefault(); x.stopPropagation(); finish(x.key === "Enter", x.currentTarget.closest("li")); } }} />
                ) : (
                  <button type="button" className={s.rowButton} aria-current={e.id === env?.id} onClick={() => setPicked(e.id)} onDoubleClick={() => setRenaming({ id: e.id, name: e.name })}>
                    <span className={`${s.grow} ${s.truncate}`}>{e.name.trim() || "Untitled"}</span>
                    {e.id === activeId && <span className={s.activeMark}>Active</span>}
                  </button>
                )}
              </li>
            ))}
          </ul>
          <div className={s.sideFooter}>
            <Button size="sm" variant="ghost" onClick={add}><Icon icon={Add01Icon} size={14} />New</Button>
            <Button size="sm" variant="ghost" onClick={() => void importEnv()}>Import .env</Button>
          </div>
        </div>
        <div className={s.main}>
          {env ? (
            <>
              <div className={s.bar}>
                <strong className={`${s.grow} ${s.truncate}`} style={{ fontWeight: 500 }}>{env.name.trim() || "Untitled"}</strong>
                <Button size="sm" variant="secondary" onClick={() => setActiveEnv(env.id === activeId ? null : env.id)}>{env.id === activeId ? "Deactivate" : "Set active"}</Button>
                <Tooltip content="Rename"><Button size="sm" variant="ghost" iconOnly aria-label="Rename environment" onClick={() => setRenaming({ id: env.id, name: env.name })}><Icon icon={PencilEdit02Icon} /></Button></Tooltip>
                <Tooltip content="Duplicate"><Button size="sm" variant="ghost" iconOnly aria-label="Duplicate environment" onClick={() => duplicate(env)}><Icon icon={Copy02Icon} /></Button></Tooltip>
                <Tooltip content="Delete"><Button size="sm" variant="ghost" iconOnly aria-label="Delete environment" onClick={() => removeEnvironment(env.id)}><Icon icon={Delete02Icon} /></Button></Tooltip>
              </div>
              <div className={s.scroll}>
                {problems.map((p) => <p key={p} className={s.warn} role="alert">{p}</p>)}
                <KeyValueTable key={env.id} label="Variables" rows={env.variables} allowSecret onChange={(variables) => patchEnvironment(env.id, { variables })} />
              </div>
            </>
          ) : <div className={s.empty}><p>Environments hold variables such as a base URL or a token. Press New, then use them as {"{{name}}"} in a request.</p></div>}
          <div className={s.bar} style={{ borderWidth: "1px 0 0" }}>
            {imported && <p className={imported.bad ? s.warn : s.muted} role="status" style={{ width: "100%" }}>{imported.text}</p>}
            <p className={s.muted}>Secret values are masked and left out of exports. {protection.text}</p>
          </div>
        </div>
      </div>
    </Shell>
  );
}
