import { Fragment, memo, useEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent } from "react";
import { Cancel01Icon, GridTableIcon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import { title } from "@/lib/format";
import { Method } from "@/shared/Method";
import { closeOthers, closeTab, closeTable, duplicateTab, isDirty, moveTab, saveTab, selectTab, selectTable, useStore } from "@/store";
import type { Tab } from "@/types";
import { menuPoint, type OpenMenu } from "./Menu";
import styles from "./Sidebar.module.css";

const Row = memo(function Row({ tab, active, openMenu }: { tab: Tab; active: boolean; openMenu: OpenMenu }) {
  const collections = useStore((s) => s.collections);
  const busy = useStore((s) => { const status = s.runs[tab.id]?.status; return status === "sending" || status === "streaming"; });
  const dirty = useMemo(() => isDirty(tab, collections), [tab, collections]);
  const name = title(tab.request);
  return (
    <div className={styles.tab} data-tab={tab.id} data-active={active || undefined} data-dirty={dirty || undefined} role="presentation" draggable
      onMouseUp={(e) => { if (e.button === 1) closeTab(tab.id); }} onMouseDown={(e) => { if (e.button === 1) e.preventDefault(); }}
      onContextMenu={(e) => {
        e.preventDefault();
        openMenu(menuPoint(e, e.currentTarget), [
          { label: "Duplicate as new tab", onSelect: () => duplicateTab(tab) },
          { label: "Save", onSelect: () => saveTab(tab.id) },
          "separator",
          { label: "Close", onSelect: () => closeTab(tab.id) },
          { label: "Close others", onSelect: () => closeOthers(tab.id), disabled: useStore.getState().tabs.length < 2 },
        ]);
      }}>
      <button type="button" role="tab" aria-selected={active} tabIndex={active ? 0 : -1} className={styles.tabButton} title={name} onClick={() => selectTab(tab.id)}>
        <Method request={tab.request} />
        <span className={styles.truncate}>{name}</span>
        {dirty && <span className="sr-only">, unsaved changes</span>}
        {busy && <span className={styles.spinner} role="img" aria-label="Sending" />}
      </button>
      <span className={styles.tabEnd}>
        {dirty && <span className={styles.dot} aria-hidden="true" />}
        <button type="button" className={styles.action} aria-label={`Close ${name}`} tabIndex={active ? 0 : -1} onClick={() => closeTab(tab.id)}><Icon icon={Cancel01Icon} size={14} /></button>
      </span>
    </div>
  );
});

export function OpenTabs({ openMenu }: { openMenu: OpenMenu }) {
  const tabs = useStore((s) => s.tabs), activeId = useStore((s) => s.activeTabId);
  const tables = useStore((s) => s.tables), tableId = useStore((s) => s.activeTableId);
  const list = useRef<HTMLDivElement>(null), dragged = useRef<string | null>(null);
  const [drop, setDrop] = useState<{ before: string | null } | null>(null);
  const focus = (id: string) => requestAnimationFrame(() => list.current?.querySelector<HTMLElement>(`[data-tab="${id}"] [role=tab]`)?.focus());
  useEffect(() => { list.current?.querySelector(`[data-tab="${activeId}"]`)?.scrollIntoView({ block: "nearest" }); }, [activeId]);

  function onKeyDown(e: KeyboardEvent) {
    const id = (e.target as Element).closest<HTMLElement>("[data-tab]")?.dataset.tab, at = tabs.findIndex((t) => t.id === id);
    if (at < 0 || e.metaKey || e.ctrlKey) return;
    if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      if (e.key === "ArrowUp" ? at > 0 : at < tabs.length - 1) { moveTab(id!, e.key === "ArrowUp" ? tabs[at - 1].id : (tabs[at + 2]?.id ?? null)); focus(id!); }
      return;
    }
    const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: tabs.length - 1 }[e.key];
    if (to !== undefined) { e.preventDefault(); const next = tabs[(to + tabs.length) % tabs.length]; focus(next.id); }
    else if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); closeTab(id!); const next = useStore.getState().activeTabId; if (next) focus(next); }
  }
  /** The tab the dragged one would land before; null is the end. */
  function target(e: DragEvent) {
    const row = (e.target as Element).closest<HTMLElement>("[data-tab]");
    if (!row) return null;
    const box = row.getBoundingClientRect(), at = tabs.findIndex((t) => t.id === row.dataset.tab);
    return e.clientY < box.top + box.height / 2 ? row.dataset.tab! : (tabs[at + 1]?.id ?? null);
  }
  const end = () => { dragged.current = null; setDrop(null); };

  return (
    <section className={styles.open} aria-label="Open">
      <h2 className={styles.heading}>Open</h2>
      <div ref={list} className={styles.tabs} role="tablist" aria-orientation="vertical" aria-label="Open requests" onKeyDown={onKeyDown}
        onDragStart={(e) => { dragged.current = (e.target as HTMLElement).dataset.tab ?? null; e.dataTransfer.setData("text/plain", dragged.current ?? ""); e.dataTransfer.effectAllowed = "move"; }}
        onDragOver={(e) => { if (!dragged.current) return; e.preventDefault(); const before = target(e); if (!drop || drop.before !== before) setDrop({ before }); }}
        onDragLeave={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) setDrop(null); }}
        onDrop={(e) => { e.preventDefault(); if (dragged.current) moveTab(dragged.current, target(e)); end(); }}
        onDragEnd={end}>
        {tabs.map((tab) => <Fragment key={tab.id}>
          <Row tab={tab} active={tab.id === activeId && !tableId} openMenu={openMenu} />
          {tables.filter((t) => t.tabId === tab.id).map((t) => (
            <div key={t.id} className={`${styles.tab} ${styles.child}`} data-active={t.id === tableId || undefined} role="presentation" onMouseUp={(e) => { if (e.button === 1) closeTable(t.id); }}>
              <button type="button" role="tab" aria-selected={t.id === tableId} className={styles.tabButton} title={`Table: ${t.name}`} onClick={() => selectTable(t.id)}><Icon icon={GridTableIcon} size={14} /><span className={styles.truncate}>{t.name}</span></button>
              <span className={styles.tabEnd}><button type="button" className={styles.action} aria-label={`Close table ${t.name}`} onClick={() => closeTable(t.id)}><Icon icon={Cancel01Icon} size={14} /></button></span>
            </div>
          ))}
        </Fragment>)}
        {drop && <DropLine list={list.current} before={drop.before} />}
      </div>
    </section>
  );
}
function DropLine({ list, before }: { list: HTMLElement | null; before: string | null }) {
  const row = before ? list?.querySelector<HTMLElement>(`[data-tab="${before}"]`) : null;
  const last = [...(list?.querySelectorAll<HTMLElement>("[data-tab]") ?? [])].at(-1);
  const top = row ? row.offsetTop : last ? last.offsetTop + last.offsetHeight : 0;
  return <span className={styles.line} style={{ top: Math.max(0, top - 1) }} aria-hidden="true" />;
}
