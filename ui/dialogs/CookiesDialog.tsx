import { useEffect, useState, type FormEvent } from "react";
import { Add01Icon, Delete02Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { Switch } from "@/components/arc/switch/switch";
import { api } from "@/api";
import { notify } from "@/store";
import type { Cookie } from "@/types";
import f from "@/request/fields.module.css";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

const blank = (domain = ""): Cookie => ({ domain, hostOnly: true, path: "/", name: "", value: "", secure: false, httpOnly: false, expires: null });
/** What a date field shows, in local time. */
const local = (at: number | null) => (at === null ? "" : new Date(at - new Date(at).getTimezoneOffset() * 60_000).toISOString().slice(0, 16));
const keyOf = (c: Cookie) => `${c.domain} ${c.path} ${c.name}`;

export function CookiesDialog() {
  const [all, setAll] = useState<Cookie[] | null>(null), [edit, setEdit] = useState<{ old: Cookie | null; now: Cookie } | null>(null), [error, setError] = useState("");
  const refresh = () => api.listCookies().then((list) => setAll([...list].sort((a, b) => keyOf(a).localeCompare(keyOf(b)))), (e) => { setAll([]); setError(String(e)); });
  useEffect(() => void refresh(), []);
  const pick = (old: Cookie | null, now = old ?? blank(edit?.now.domain)) => { setError(""); setEdit({ old, now }); };
  const set = (patch: Partial<Cookie>) => setEdit((e) => e && { ...e, now: { ...e.now, ...patch } });
  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!edit) return;
    try { await api.setCookie(edit.old, edit.now); setError(""); await refresh(); setEdit({ old: edit.now, now: edit.now }); } catch (x) { setError(String(x)); }
  };
  const remove = async (c: Cookie) => {
    await api.deleteCookie(c); setEdit(null); await refresh();
    notify(`Deleted ${c.name}`, undefined, () => void api.setCookie(null, c).then(refresh));
  };
  const clear = async () => {
    const gone = all ?? [];
    await api.clearCookies(); setEdit(null); await refresh();
    notify("Cleared cookies", undefined, () => void Promise.all(gone.map((c) => api.setCookie(null, c))).then(refresh));
  };
  const sites = [...new Set((all ?? []).map((c) => c.domain))], now = edit?.now;
  const field = (name: string, value: string, change: (v: string) => void, placeholder = "") => (
    <label className={f.field}>{name}<input className={`${f.input} ${f.mono}`} value={value} placeholder={placeholder} spellCheck={false} autoCapitalize="off" autoCorrect="off" autoComplete="off" onChange={(e) => change(e.target.value)} /></label>
  );
  return (
    <Shell title="Cookies" description="Saved from responses and sent with later requests, until you quit Yonder." width={820} tall>
      <div className={s.split}>
        <div className={s.side} style={{ width: 280 }}>
          <ul className={s.list} aria-label="Cookies">
            {sites.map((site) => (
              <li key={site}>
                <p className={s.muted} style={{ padding: "8px 10px 4px" }}>{site}</p>
                <ul className={s.list} style={{ padding: 0 }}>
                  {all!.filter((c) => c.domain === site).map((c) => (
                    <li key={keyOf(c)} className={s.row} data-selected={!!edit?.old && keyOf(edit.old) === keyOf(c)}>
                      <button type="button" className={s.rowButton} onClick={() => pick(c)}><span className={s.truncate}>{c.name}</span><span className={`${s.grow} ${s.truncate} ${s.muted}`}>{c.value}</span></button>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
          <div className={s.sideFooter}>
            <Button size="sm" variant="ghost" onClick={() => pick(null)}><Icon icon={Add01Icon} size={14} />Add cookie</Button>
            <Button size="sm" variant="ghost" disabled={!all?.length} onClick={() => void clear()}>Clear all</Button>
          </div>
        </div>
        <div className={s.main}>
          {now ? (
            <form className={s.scroll} style={{ paddingTop: 12 }} onSubmit={(e) => void save(e)}>
              <div className={f.form}>
                {field("Name", now.name, (name) => set({ name }), "session")}
                {field("Value", now.value, (value) => set({ value }))}
                {field("Site", now.domain, (domain) => set({ domain }), "api.example.com")}
                <Switch label="Also send to its subdomains" checked={!now.hostOnly} onCheckedChange={(on) => set({ hostOnly: !on })} />
                {field("Path", now.path, (path) => set({ path }), "/")}
                <Switch label="Only over HTTPS" checked={now.secure} onCheckedChange={(secure) => set({ secure })} />
                <label className={f.field}>Expires<input className={f.input} type="datetime-local" value={local(now.expires)} onChange={(e) => set({ expires: e.target.value ? new Date(e.target.value).getTime() : null })} /></label>
                <p className={f.hint}>Leave the date empty to keep it until you quit.</p>
                {error && <p className={s.warn} role="alert">{error}</p>}
                <div className={f.toolbar}>
                  <Button size="sm" type="submit" disabled={!now.name.trim() || !now.domain.trim() || now === edit.old}>{edit.old ? "Save changes" : "Add cookie"}</Button>
                  {edit.old && <Button size="sm" type="button" variant="ghost" onClick={() => void remove(edit.old!)}><Icon icon={Delete02Icon} size={14} />Delete</Button>}
                </div>
              </div>
            </form>
          ) : <div className={s.empty}>{error ? <p className={s.warn}>{error}</p> : <p>{all?.length ? "Pick a cookie to see or change it." : all && "No cookies yet. They appear here when a response sets one, or you can add your own."}</p>}</div>}
        </div>
      </div>
    </Shell>
  );
}
