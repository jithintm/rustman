import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Alert02Icon, ArrowDownLeft01Icon, ArrowUpRight01Icon, Copy01Icon, InformationCircleIcon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { bytes, prettyJson } from "@/lib/format";
import { composing } from "@/shared/keys";
import { MAX_EVENTS, notify, sendMessage } from "@/store";
import type { StreamEvent } from "@/types";
import { Action, copy, Empty } from "./common";
import s from "./ResponsePane.module.css";

// Events carry the run id, not their own, and old ones are trimmed, so identity is the only stable key.
const ids = new WeakMap<StreamEvent, number>();
let next = 0;
const idOf = (e: StreamEvent) => { let n = ids.get(e); if (n === undefined) ids.set(e, (n = next++)); return n; };

const KIND = {
  open: ["Connected", InformationCircleIcon], sent: ["Sent", ArrowUpRight01Icon], message: ["Received", ArrowDownLeft01Icon],
  close: ["Closed", InformationCircleIcon], error: ["Error", Alert02Icon],
} as const;
const pad = (n: number, width = 2) => String(n).padStart(width, "0");
const time = (at: number) => { const d = new Date(at); return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`; };
const binary = (e: StreamEvent) => e.event === "binary";
const summary = (e: StreamEvent) =>
  binary(e) ? `Binary frame, ${bytes(Math.floor((e.data.length * 3) / 4) - (e.data.match(/=+$/)?.[0].length ?? 0))}`
    : e.kind === "open" || e.kind === "close" ? `${KIND[e.kind][0]}${e.data ? ` (${e.data})` : ""}`
    : e.data.slice(0, 400);

const Row = memo(function Row({ event, open, onToggle }: { event: StreamEvent; open: boolean; onToggle: (e: StreamEvent) => void }) {
  const [label, icon] = KIND[event.kind];
  return (
    <li className={s.event} data-kind={event.kind}>
      <button type="button" aria-expanded={open} onClick={() => onToggle(event)}>
        <span className={s.direction} title={label}><Icon icon={icon} size={14} /><span className="sr-only">{label}</span></span>
        <time className="mono">{time(event.at)}</time>
        {event.event && !binary(event) && <b className="mono">{event.event}</b>}
        <span className="mono">{summary(event)}</span>
      </button>
      {open && (
        <div className={s.detail}>
          <pre className="mono selectable">{binary(event) ? event.data : prettyJson(event.data) ?? (event.data || "No data")}</pre>
          <Action label={binary(event) ? "Copy as base64" : "Copy data"} icon={Copy01Icon} onClick={() => void copy(event.data, "Copied event data")} />
        </div>
      )}
    </li>
  );
});

export function Events({ events, wrap }: { events: StreamEvent[]; wrap: boolean }) {
  const [filter, setFilter] = useState(""), [open, setOpen] = useState<ReadonlySet<StreamEvent>>(new Set());
  const log = useRef<HTMLDivElement>(null), stick = useRef(true), [behind, setBehind] = useState(false);
  const toggle = useCallback((e: StreamEvent) => {
    setOpen((now) => { const set = new Set(now); if (!set.delete(e)) set.add(e); return set; });
  }, []);
  const needle = filter.toLowerCase();
  const shown = needle ? events.filter((e) => `${e.event}\n${binary(e) ? "binary" : e.data}\n${KIND[e.kind][0]}`.toLowerCase().includes(needle)) : events;
  const bottom = () => { const el = log.current; if (el) el.scrollTop = el.scrollHeight; stick.current = true; setBehind(false); };
  useLayoutEffect(() => { if (stick.current && log.current) log.current.scrollTop = log.current.scrollHeight; }, [events, filter]);
  // Opening a row near the end moves the bottom away, which must pause following.
  useLayoutEffect(() => {
    const el = log.current;
    if (!el || !open.size) return;
    stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
    setBehind(!stick.current);
  }, [open]);
  return (
    <>
      <div className={s.toolbar}>
        <input className={s.input} type="search" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filter events" aria-label="Filter events" />
        <span className={s.muted}>{needle ? `${shown.length} of ${events.length}` : events.length >= MAX_EVENTS ? `Latest ${MAX_EVENTS} events` : `${events.length} ${events.length === 1 ? "event" : "events"}`}</span>
        {behind && <Button size="sm" variant="ghost" onClick={bottom}>Jump to latest</Button>}
        <Action label="Copy shown events" icon={Copy01Icon} disabled={!shown.length}
          onClick={() => void copy(shown.map((e) => `${time(e.at)} ${e.kind}${e.event ? ` ${e.event}` : ""} ${e.data}`).join("\n"), "Copied events")} />
      </div>
      <div ref={log} className={s.log} data-wrap={wrap} tabIndex={0} role="log" aria-label="Events" aria-live="off"
        onScroll={(e) => { const el = e.currentTarget; stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24; setBehind(!stick.current); }}>
        {shown.length ? <ul className={s.list}>{shown.map((e) => <Row key={idOf(e)} event={e} open={open.has(e)} onToggle={toggle} />)}</ul>
          : <Empty title={events.length ? "No events match" : "Waiting for events"} />}
      </div>
    </>
  );
}

/** Unsent messages by tab. The composer unmounts on a tab switch and while reconnecting. */
const unsent = new Map<string, string>();

export function Composer({ tabId, connected }: { tabId: string; connected: boolean }) {
  const [text, setText] = useState(unsent.get(tabId) ?? "");
  useEffect(() => { unsent.set(tabId, text); }, [text]);
  const submit = async () => {
    if (!connected || !text) return;
    try { await sendMessage(tabId, text); setText((now) => (now === text ? "" : now)); } catch (e) { notify("Message not sent", String(e)); }
  };
  return (
    <form className={s.composer} onSubmit={(e) => { e.preventDefault(); void submit(); }}>
      <textarea className="mono" rows={2} value={text} disabled={!connected} aria-label="Message" spellCheck={false} autoCorrect="off" autoCapitalize="off"
        placeholder={connected ? "Message. Enter sends, Shift+Enter adds a line" : "Not connected. Reconnect to send messages"}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.metaKey && !e.ctrlKey && !composing(e)) { e.preventDefault(); void submit(); } }} />
      <Button size="sm" type="submit" disabled={!connected || !text}>Send</Button>
    </form>
  );
}
