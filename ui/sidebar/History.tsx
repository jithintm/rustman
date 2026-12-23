import { memo, useDeferredValue, useMemo, useState, type KeyboardEvent } from "react";
import { Bookmark02Icon, Cancel01Icon, Delete02Icon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import { ago, statusTone } from "@/lib/format";
import { maskUrl } from "@/lib/secret";
import { Method } from "@/shared/Method";
import { clearHistory, openHistory, removeHistory, useStore } from "@/store";
import type { HistoryEntry } from "@/types";
import { IconButton } from "./IconButton";
import { SearchInput } from "./SearchInput";
import styles from "./Sidebar.module.css";

/** gRPC codes are not HTTP statuses: 0 is success there. */
function status({ request, status, failed }: HistoryEntry): { text: string; tone: ReturnType<typeof statusTone> } {
  if (failed) return { text: "Failed", tone: "danger" };
  if (request.protocol === "grpc") return status === 0 ? { text: "OK", tone: "success" } : { text: `Code ${status}`, tone: "danger" };
  return { text: String(status), tone: statusTone(status) };
}
function day(at: number): string {
  if (!at) return "Earlier";
  const today = new Date(), yesterday = new Date();
  yesterday.setDate(today.getDate() - 1);
  const d = new Date(at), key = d.toDateString();
  if (key === today.toDateString()) return "Today";
  if (key === yesterday.toDateString()) return "Yesterday";
  return d.toLocaleDateString([], { day: "numeric", month: "long", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" });
}

const Entry = memo(function Entry({ entry, tabbable }: { entry: HistoryEntry; tabbable: boolean }) {
  const { text, tone } = status(entry), url = maskUrl(entry.request.url) || "No URL";
  return (
    <li className={styles.entry} data-entry={entry.id}>
      <button type="button" className={styles.entryButton} tabIndex={tabbable ? 0 : -1} title={`${url}\n${ago(entry.at)}`} onClick={() => void openHistory(entry)}>
        <Method request={entry.request} />
        <span className={styles.truncate}>{url.replace(/^\w+:\/\//, "")}</span>
        {entry.saved && <span className={styles.saved} role="img" aria-label="Response saved"><Icon icon={Bookmark02Icon} size={14} /></span>}
        <span className={styles.meta}><span data-tone={tone}>{text}</span><span>{ago(entry.at)}</span></span>
      </button>
      <button type="button" className={styles.action} tabIndex={tabbable ? 0 : -1} aria-label={`Remove ${url} from history`} onClick={() => removeHistory(entry.id)}><Icon icon={Cancel01Icon} size={14} /></button>
    </li>
  );
});

export function HistoryList({ query, setQuery }: { query: string; setQuery: (q: string) => void }) {
  const history = useStore((s) => s.history), search = useDeferredValue(query);
  const [onlySaved, setOnlySaved] = useState(false), anySaved = history.some((h) => h.saved), only = onlySaved && anySaved;
  const [focusId, setFocusId] = useState<string | null>(null);
  const { shown, groups } = useMemo(() => {
    const q = search.trim().toLowerCase();
    const pool = only ? history.filter((h) => h.saved) : history;
    const shown = q ? pool.filter((h) => `${h.request.method} ${h.request.url} ${h.request.name} ${status(h).text}`.toLowerCase().includes(q)) : pool;
    const groups = new Map<string, HistoryEntry[]>();
    for (const h of shown) { const key = day(h.at); if (!groups.get(key)?.push(h)) groups.set(key, [h]); }
    return { shown, groups: [...groups] };
  }, [history, search, only]);
  const tabbable = shown.some((h) => h.id === focusId) ? focusId : shown[0]?.id;

  function onKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    const id = (e.target as Element).closest<HTMLElement>("[data-entry]")?.dataset.entry, at = shown.findIndex((h) => h.id === id);
    if (at < 0 || e.metaKey || e.ctrlKey || e.altKey) return;
    const box = e.currentTarget;
    const focus = (next?: string) => { if (next) box.querySelector<HTMLElement>(`[data-entry="${next}"] button`)?.focus(); };
    const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: shown.length - 1 }[e.key];
    if (to !== undefined) { e.preventDefault(); focus(shown[to]?.id); }
    else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      const next = (shown[at + 1] ?? shown[at - 1])?.id;
      removeHistory(id!);
      requestAnimationFrame(() => focus(next));
    }
  }

  return (
    <div className={styles.view}>
      <div className={styles.toolbar}>
        <SearchInput label="Search history" value={query} onChange={setQuery} />
        {anySaved && <IconButton label={only ? "Show all history" : "Show only saved responses"} icon={Bookmark02Icon} pressed={only} onClick={() => setOnlySaved(!only)} />}
        <IconButton label="Clear history" icon={Delete02Icon} disabled={history.every((h) => h.saved)} onClick={clearHistory} />
      </div>
      {!shown.length ? (
        <div className={styles.empty}>{history.length ? <><p>Nothing matches "{search.trim()}".</p><p>Try a URL, method or status.</p></> : <p>No history yet. Send a request and it shows up here.</p>}</div>
      ) : (
        <div className={styles.scroll} onKeyDown={onKeyDown} onFocus={(e) => { const id = (e.target as Element).closest<HTMLElement>("[data-entry]")?.dataset.entry; if (id) setFocusId(id); }}>
          {groups.map(([name, entries]) => (
            <section key={name} aria-label={name}>
              <h3 className={styles.day}>{name}</h3>
              <ul>{entries.map((h) => <Entry key={h.id} entry={h} tabbable={h.id === tabbable} />)}</ul>
            </section>
          ))}
        </div>
      )}
    </div>
  );
}
