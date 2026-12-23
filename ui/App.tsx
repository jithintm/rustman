import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { findLook, paint } from "@/theme/theme";
import { SidebarLeftIcon } from "@hugeicons/core-free-icons";
import { Alert } from "@/components/arc/alert/alert";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { native, onMenu } from "@/api";
import { watchFolders } from "@/folders";
import { Dialogs } from "@/dialogs/Dialogs";
import { RequestPane } from "@/request/RequestPane";
import { ResponsePane } from "@/response/ResponsePane";
import { Notice } from "@/shared/Notice";
import { Palette } from "@/sidebar/Palette";
import { Sidebar } from "@/sidebar/Sidebar";
import { TableView } from "@/table/TableView";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { activeTab, cancel, closeTab, closeTable, flush, load, hideResponse, leaveTable, openTab, patchSettings, quit, reopenTab, saveTab, selectTab, send, setDialog, setPalette, stepTab, useActiveTab, useStore } from "@/store";

/** Every shortcut and menu item ends up here. */
export function command(id: string) {
  const tab = activeTab(), s = useStore.getState();
  // The native menu fires whatever has focus. Behind a palette or dialog only closing it and quitting make sense.
  if (s.palette && id !== "palette" && id !== "quit") return id === "close-tab" ? setPalette(false) : undefined;
  if (s.dialog && id !== "close-tab" && id !== "quit") return;
  if (s.activeTableId) {
    if (id === "close-tab") return closeTable(s.activeTableId);
    if (id === "send" || id === "focus-url") leaveTable();
  }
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
    case "focus-url": return void requestAnimationFrame(() => window.dispatchEvent(new Event("focus-url")));
    case "settings": case "themes": case "import": case "code": case "environments": case "cookies": case "network": return setDialog({ kind: id });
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
/** Below this the two panes take turns instead of sitting side by side. */
const NARROW = 720, LARGER = 0.64;
type Pane = "request" | "response";
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

export default function App() {
  const loaded = useStore((s) => s.loaded), notice = useStore((s) => s.notices.at(-1)), locked = useStore((s) => s.locked), settings = useStore((s) => s.settings), tab = useActiveTab();
  useEffect(watchFolders, []);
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

  const run = useStore((s) => (tab ? s.runs[tab.id] : undefined)), hidden = useStore((s) => !!tab && !!run && s.hiddenRuns[tab.id] === run.id);
  const table = useStore((s) => s.tables.find((t) => t.id === s.activeTableId));
  // A new response takes the lead until the other pane is used.
  const [lead, setLead] = useState<{ run?: string; pane: Pane }>({ pane: "response" }), using: Pane = lead.run === run?.id ? lead.pane : "response";
  const [width, setWide] = useState(Infinity), pointer = useRef(false), wait = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => {
    const el = document.querySelector("main.sheet");
    if (!el) return;
    const watch = new ResizeObserver(([e]) => setWide(e.contentRect.width));
    watch.observe(el);
    return () => watch.disconnect();
  }, [loaded]);
  // Moving at once would pull the text away from under a double click or a selection.
  const use = (pane: Pane) => {
    clearTimeout(wait.current);
    const id = run?.id;
    wait.current = setTimeout(() => { if (window.getSelection()?.isCollapsed !== false) setLead({ run: id, pane }); }, 220);
  };
  const watch = (pane: Pane) => ({ onPointerDown: () => { pointer.current = true; clearTimeout(wait.current); }, onClick: () => { pointer.current = false; use(pane); }, onFocus: () => { if (!pointer.current) use(pane); } });
  useEffect(() => {
    const up = () => { setTimeout(() => { pointer.current = false; }); };
    const esc = (e: KeyboardEvent) => {
      const s = useStore.getState(), el = e.target as Element;
      if (e.key !== "Escape" || e.defaultPrevented || s.dialog || s.palette || s.activeTableId || !s.activeTabId || !s.runs[s.activeTabId]) return;
      if (el.closest?.("input, textarea, select, [aria-label=Request]") || document.querySelector("[role=menu], [role=dialog], [role=listbox], .cm-panel, .cm-tooltip")) return;
      hideResponse(s.activeTabId);
    };
    window.addEventListener("pointerup", up); window.addEventListener("keydown", esc);
    return () => { window.removeEventListener("pointerup", up); window.removeEventListener("keydown", esc); };
  }, []);

  const [dropping, setDropping] = useState(false);
  useEffect(() => {
    const files = (e: DragEvent) => !!e.dataTransfer?.types.includes("Files"), busy = () => { const s = useStore.getState(); return !s.loaded || !!s.dialog || s.palette; };
    // Without this a dropped file would replace the whole app.
    const over = (e: DragEvent) => { if (!files(e)) return; e.preventDefault(); setDropping(!busy()); };
    const leave = (e: DragEvent) => { if (!e.relatedTarget) setDropping(false); };
    const drop = (e: DragEvent) => { setDropping(false); if (!files(e) || e.defaultPrevented) return; e.preventDefault(); const list = [...e.dataTransfer!.files]; if (!busy() && list.length) setDialog({ kind: "import", files: list }); };
    window.addEventListener("dragover", over); window.addEventListener("dragleave", leave); window.addEventListener("drop", drop);
    return () => { window.removeEventListener("dragover", over); window.removeEventListener("dragleave", leave); window.removeEventListener("drop", drop); };
  }, []);

  if (!loaded) return <div className="boot" data-tauri-drag-region>{notice && <Alert tone="danger" title={notice.title}>{notice.description}{!locked && " Your file was left unchanged."}
    <span className="boot-actions"><Button size="sm" onClick={() => void load()}>Try again</Button>{locked && <Button size="sm" variant="secondary" onClick={() => void load(true)}>Open without passwords</Button>}</span></Alert>}</div>;
  const side = settings.layout === "side", open = settings.sidebarOpen;
  const setWidth = (width: number) => patchSettings({ sidebarWidth: clamp(width, 200, 460) });
  const setSplit = (split: number) => patchSettings({ split: clamp(split, 0.2, 0.8), follow: false });
  const share = settings.follow ? (using === "request" ? LARGER : 1 - LARGER) : settings.split;
  const both = !!run && !hidden, turns = both && side && width < NARROW;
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
        {table ? <TableView key={table.id} table={table} /> : tab && (
          <>
            <RequestPane.Bar key={`bar-${tab.id}`} tab={tab} />
            {turns && <div className="turns"><SegmentedControl label="Pane" value={using} onValueChange={(v) => setLead({ run: run.id, pane: v as Pane })} options={[{ value: "request", label: "Request" }, { value: "response", label: "Response" }]} /></div>}
            <div ref={panes} className={`panes${side ? "" : " stacked"}${settings.follow ? " follow" : ""}`}>
              {(!turns || using === "request") && <section className="pane" aria-label="Request" style={{ flex: `${both && !turns ? share : 1} 1 0` }} {...watch("request")}><RequestPane key={tab.id} tab={tab} /></section>}
              {both && !turns && <div className="pane-grip" role="separator" tabIndex={0} aria-orientation={side ? "vertical" : "horizontal"} aria-label="Resize request and response" aria-valuenow={Math.round(share * 100)}
                title={settings.follow ? "Drag to fix the sizes" : "Double-click to give more room to the side in use"}
                onDoubleClick={() => patchSettings({ follow: true })}
                onKeyDown={(e) => { const by = { ArrowLeft: -0.02, ArrowUp: -0.02, ArrowRight: 0.02, ArrowDown: 0.02 }[e.key]; if (by) { e.preventDefault(); setSplit(share + by); } }}
                onPointerDown={(e) => { const box = panes.current!.getBoundingClientRect(); drag(e, (m) => setSplit(side ? (m.clientX - box.left) / box.width : (m.clientY - box.top) / box.height)); }} />}
              {both && (!turns || using === "response") && <section className="pane" aria-label="Response" style={{ flex: `${turns ? 1 : 1 - share} 1 0` }} {...watch("response")}><ResponsePane key={tab.id} tab={tab} /></section>}
            </div>
          </>
        )}
      </main>
      {dropping && <div className="dropping" role="status"><div><strong>Drop to import</strong><span>Postman, OpenAPI, Swagger, cURL or .env</span></div></div>}
      <Palette /><Dialogs /><Notice />
    </div>
  );
}
