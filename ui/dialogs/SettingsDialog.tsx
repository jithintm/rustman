import { useState } from "react";
import { Button } from "@/components/arc/button/button";
import { Kbd } from "@/components/arc/kbd/kbd";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { Switch } from "@/components/arc/switch/switch";
import { api, openLink } from "@/api";
import dawn from "@/icons/yonder-dawn.svg";
import night from "@/icons/yonder-night.svg";
import { installUpdate, notify, patchSettings, restart, setDialog, useStore } from "@/store";
import { findLook } from "@/theme/theme";
import type { Settings, UpdateInfo } from "@/types";
import s from "./dialogs.module.css";
import { useProtection } from "./protection";
import { Shell } from "./Shell";

/** Mirrors the menu in src-tauri/src/lib.rs, plus the tab number keys. */
const SHORTCUTS: [string, string][] = [
  ["Send", "mod+enter"], ["Cancel", "mod+."], ["New request", "mod+t"], ["Close tab", "mod+w"], ["Reopen closed tab", "mod+shift+t"], ["Save", "mod+s"], ["Import", "mod+o"], ["Edit URL", "mod+l"],
  ["Command palette", "mod+k"], ["Toggle sidebar", "mod+\\"], ["Toggle response layout", "mod+shift+l"], ["Next tab", "ctrl+tab"], ["Previous tab", "ctrl+shift+tab"], ["Go to tab 1 to 9", "mod+1"],
  ["Environments", "mod+e"], ["Generate code", "mod+shift+c"], ["Settings", "mod+,"], ["Quit", "mod+q"],
];

const ICONS = [{ id: "night", name: "Night", image: night }, { id: "dawn", name: "Dawn", image: dawn }] as const;

export function SettingsDialog() {
  const settings = useStore((st) => st.settings);
  const [update, setUpdate] = useState<UpdateInfo | string | null>(null), [checking, setChecking] = useState(false);
  const pending = useStore((st) => st.update);
  const protection = useProtection();
  const check = async () => {
    setChecking(true);
    try { setUpdate(await api.checkUpdate()); } catch (e) { setUpdate(String(e)); }
    setChecking(false);
  };
  return (
    <Shell title="Settings" width={560} tall>
      <div className={s.scroll}>
        <section className={s.section} aria-label="Appearance">
          <h3>Appearance</h3>
          <div className={s.field}><span>Theme</span><span className={s.inline}><span className={s.muted}>{findLook(settings.look, settings.looks).name}</span><Button size="sm" variant="secondary" onClick={() => setDialog({ kind: "themes" })}>Change theme</Button></span></div>
          <div className={s.field}><span>App icon</span><span className={s.icons} role="radiogroup" aria-label="App icon">
            {ICONS.map((i) => <button key={i.id} type="button" role="radio" aria-checked={settings.icon === i.id} onClick={() => { patchSettings({ icon: i.id }); void api.setIcon(i.id).catch((e) => notify("The icon was not changed", String(e))); }}><img src={i.image} alt="" />{i.name}</button>)}
          </span></div>
          <div className={s.field}><span>Response layout</span><SegmentedControl label="Response layout" value={settings.layout} onValueChange={(layout) => patchSettings({ layout: layout as Settings["layout"] })} options={[{ value: "side", label: "Side by side" }, { value: "stacked", label: "Stacked" }]} /></div>
          <div className={s.field}><span>Give more room to the side I am using</span><Switch aria-label="Give more room to the side I am using" checked={settings.follow} onCheckedChange={(follow) => patchSettings({ follow })} /></div>
          <div className={s.field}><span>Wrap long lines</span><Switch aria-label="Wrap long lines" checked={settings.wrap} onCheckedChange={(wrap) => patchSettings({ wrap })} /></div>
        </section>
        <section className={s.section} aria-label="Updates">
          <h3>Updates</h3>
          <div className={s.field}><span>Install updates automatically<br /><span className={s.muted}>They install while you work and start the next time Yonder opens.</span></span><Switch aria-label="Install updates automatically" checked={settings.checkUpdates} onCheckedChange={(checkUpdates) => patchSettings({ checkUpdates })} /></div>
          <div className={s.field}>
            <p className={`${s.grow} ${typeof update === "string" ? s.warn : s.muted}`} role="status">
              {pending ? (pending.ready ? `${pending.version ? `Version ${pending.version}` : "A new version"} is installed. Restart to use it.` : `Installing version ${pending.version}. You can keep working.`) : update === null ? "" : typeof update === "string" ? update : update.newer ? `Version ${update.latest} is available. You have ${update.current}.` : `You have the latest version, ${update.current}.`}
            </p>
            {pending ? <Button size="sm" loading={!pending.ready} onClick={() => { setDialog(null); void restart(); }}>Restart</Button> : <>
              {typeof update === "object" && update?.newer && <><Button size="sm" variant="ghost" onClick={() => void openLink(update.url)}>View release</Button><Button size="sm" onClick={() => void installUpdate(update.latest).catch((e) => setUpdate(String(e)))}>Install</Button></>}
              <Button size="sm" variant="secondary" loading={checking} onClick={() => void check()}>Check now</Button>
            </>}
          </div>
        </section>
        <section className={s.section} aria-label="Network">
          <h3>Network</h3>
          <div className={s.field}><span className={s.grow}>Proxy and client certificates<br /><span className={s.muted}>For company networks, and servers that ask who you are.</span></span><Button size="sm" variant="secondary" onClick={() => setDialog({ kind: "network" })}>Set up</Button></div>
        </section>
        <section className={s.section} aria-label="Data">
          <h3>Data</h3>
          <div className={s.field}>
            <span className={s.grow}>Cookies<br /><span className={s.muted}>Saved from responses and sent with later requests, until you quit.</span></span>
            <Button size="sm" variant="secondary" onClick={() => setDialog({ kind: "cookies" })}>View cookies</Button>
          </div>
          <div className={s.field}>
            <span className={s.grow}>Passwords and tokens<br /><span className={protection.safe === false ? s.warn : s.muted}>{protection.text}</span></span>
          </div>
        </section>
        <section className={s.section} aria-label="Keyboard shortcuts">
          <h3>Keyboard shortcuts</h3>
          <dl className={s.shortcuts}>{SHORTCUTS.map(([name, keys]) => <div key={name}><dt>{name}</dt><dd><Kbd keys={keys} size="sm" platform="mac" /></dd></div>)}</dl>
        </section>
      </div>
    </Shell>
  );
}
