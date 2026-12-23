import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { findLook, paint } from "@/theme/theme";
import { SidebarLeftIcon } from "@hugeicons/core-free-icons";
import { Alert } from "@/components/arc/alert/alert";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { native, onMenu } from "@/api";
import { Dialogs } from "@/dialogs/Dialogs";
import { RequestPane } from "@/request/RequestPane";
import { ResponsePane } from "@/response/ResponsePane";
import { Notice } from "@/shared/Notice";
import { Palette } from "@/sidebar/Palette";
import { Sidebar } from "@/sidebar/Sidebar";
import { activeTab, cancel, closeTab, flush, openTab, patchSettings, quit, reopenTab, saveTab, selectTab, send, setDialog, setPalette, stepTab, useActiveTab, useStore } from "@/store";

/** Every shortcut and menu item ends up here. */
export function command(id: string) {
  const tab = activeTab(), s = useStore.getState();
  // The native menu fires whatever has focus. Behind a palette or dialog only closing it and quitting make sense.
  if (s.palette && id !== "palette" && id !== "quit") return id === "close-tab" ? setPalette(false) : undefined;
  if (s.dialog && id !== "close-tab" && id !== "quit") return;
  switch (id) {
    case "new-tab": return openTab();
    case "close-tab": return s.dialog ? setDialog(null) : tab && closeTab(tab.id);
    case "reopen-tab": return reopenTab();
    case "save": return tab && saveTab(tab.id);
    case "send": return tab && void send(tab.id);
    case "cancel": return tab && cancel(tab.id);
    case "next-tab": return stepTab(1);
    case "prev-tab": return stepTab(-1);
    case "palette": return setPalette(!s.palette);
    case "sidebar": return patchSettings({ sidebarOpen: !s.settings.sidebarOpen });
    case "layout": return patchSettings({ layout: s.settings.layout === "side" ? "stacked" : "side" });
    case "focus-url": return window.dispatchEvent(new Event("focus-url"));
    case "settings": case "themes": case "import": case "code": case "environments": return setDialog({ kind: id });
    case "quit": return void quit();
  }
}
// The native menu owns these in the app. A browser has no menu, so development needs its own keys.
const KEYS: Record<string, string> = { "k": "palette", "\\": "sidebar", "Enter": "send", ".": "cancel", "s": "save", "e": "environments", "o": "import", ",": "settings" };

function drag(event: ReactPointerEvent, move: (e: PointerEvent) => void) {
  event.preventDefault();
  const el = event.currentTarget; el.setPointerCapture(event.pointerId);
  const stop = () => { el.removeEventListener("pointermove", move as EventListener); el.removeEventListener("pointerup", stop); el.removeEventListener("pointercancel", stop); };
  el.addEventListener("pointermove", move as EventListener); el.addEventListener("pointerup", stop); el.addEventListener("pointercancel", stop);
}
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

export default function App() {
  const loaded = useStore((s) => s.loaded), notice = useStore((s) => s.notices.at(-1)), settings = useStore((s) => s.settings), tab = useActiveTab();
  const [peek, setPeek] = useState(false), panes = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => paint(findLook(settings.look, settings.looks), settings.theme === "system" ? (dark.matches ? "dark" : "light") : settings.theme);
    apply(); dark.addEventListener("change", apply);
    return () => dark.removeEventListener("change", apply);
  }, [settings.theme, settings.look, settings.looks]);

  useEffect(() => {
    onMenu(command);
    const key = (e: KeyboardEvent) => {
      if (!e.metaKey) return;
      if (/^[1-9]$/.test(e.key)) { const { tabs, dialog, palette } = useStore.getState(); if (dialog || palette) return; const t = e.key === "9" ? tabs.at(-1) : tabs[Number(e.key) - 1]; if (t) { e.preventDefault(); selectTab(t.id); } }
      else if (!native && !e.shiftKey && KEYS[e.key]) { e.preventDefault(); command(KEYS[e.key]); }
    };
    const blur = () => void flush();
    // WebKit's own menu offers Reload, which would drop responses and closed tabs. Text keeps it for Copy and Paste.
    const menu = (e: MouseEvent) => { if (!(e.target as Element).closest("input, textarea, .cm-editor, .selectable")) e.preventDefault(); };
    window.addEventListener("keydown", key); window.addEventListener("blur", blur); window.addEventListener("contextmenu", menu);
    return () => { window.removeEventListener("keydown", key); window.removeEventListener("blur", blur); window.removeEventListener("contextmenu", menu); };
  }, []);

  if (!loaded) return <div className="boot" data-tauri-drag-region>{notice && <Alert tone="danger" title={notice.title}>{notice.description} Your file was left unchanged.</Alert>}</div>;
  const side = settings.layout === "side", open = settings.sidebarOpen;
  const setWidth = (width: number) => patchSettings({ sidebarWidth: clamp(width, 200, 460) });
  const setSplit = (split: number) => patchSettings({ split: clamp(split, 0.2, 0.8) });
  return (
    <div className={open ? "shell" : "shell no-side"}>
      {(open || peek) && (
        <aside className={open ? "side" : "side floating"} style={{ width: settings.sidebarWidth }} onPointerLeave={() => setPeek(false)}>
          <Sidebar />
          {open && <div className="side-grip" role="separator" tabIndex={0} aria-orientation="vertical" aria-label="Resize sidebar" aria-valuenow={settings.sidebarWidth} aria-valuemin={200} aria-valuemax={460}
            onKeyDown={(e) => { const by = { ArrowLeft: -16, ArrowRight: 16 }[e.key]; if (by) { e.preventDefault(); setWidth(settings.sidebarWidth + by); } }}
            onPointerDown={(e) => drag(e, (m) => setWidth(m.clientX))} />}
        </aside>
      )}
      {!open && <><div className="peek-edge" onPointerEnter={() => setPeek(true)} /><Button className="expand" iconOnly size="sm" variant="ghost" aria-label="Show sidebar" onClick={() => patchSettings({ sidebarOpen: true })}><Icon icon={SidebarLeftIcon} /></Button></>}
      <main className="sheet">
        {tab && (
          <>
            <RequestPane.Bar key={`bar-${tab.id}`} tab={tab} />
            <div ref={panes} className={side ? "panes" : "panes stacked"}>
              <section className="pane" aria-label="Request" style={{ flex: `${settings.split} 1 0` }}><RequestPane key={tab.id} tab={tab} /></section>
              <div className="pane-grip" role="separator" tabIndex={0} aria-orientation={side ? "vertical" : "horizontal"} aria-label="Resize request and response" aria-valuenow={Math.round(settings.split * 100)}
                onDoubleClick={() => setSplit(0.5)}
                onKeyDown={(e) => { const by = { ArrowLeft: -0.02, ArrowUp: -0.02, ArrowRight: 0.02, ArrowDown: 0.02 }[e.key]; if (by) { e.preventDefault(); setSplit(settings.split + by); } }}
                onPointerDown={(e) => { const box = panes.current!.getBoundingClientRect(); drag(e, (m) => setSplit(side ? (m.clientX - box.left) / box.width : (m.clientY - box.top) / box.height)); }} />
              <section className="pane" aria-label="Response" style={{ flex: `${1 - settings.split} 1 0` }}><ResponsePane key={tab.id} tab={tab} /></section>
            </div>
          </>
        )}
      </main>
      <Palette /><Dialogs /><Notice />
    </div>
  );
}
