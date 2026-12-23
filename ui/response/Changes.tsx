import { Button } from "@/components/arc/button/button";
import type { diff } from "@/lib/diff";
import { bytes, duration } from "@/lib/format";
import { keepBaseline, type Baseline } from "@/store";
import type { HttpResponse } from "@/types";
import { Empty } from "./common";
import s from "./Changes.module.css";

const WORD = { added: "Added", removed: "Removed", changed: "Changed" };
const time = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", second: "2-digit" });

/** What is different from the response before this one, or from one that was kept. */
export function Changes({ tabId, res, base, result }: { tabId: string; res: HttpResponse; base: Baseline; result: ReturnType<typeof diff> | null }) {
  const old = base.http, facts: [string, string, string][] = [["Status", String(old.status), String(res.status)], ["Time", duration(old.totalMs), duration(res.totalMs)], ["Size", bytes(old.sizeBytes), bytes(res.sizeBytes)]];
  return (
    <div className={s.root}>
      <div className={s.head}>
        <span>Compared with the {base.kept ? "kept" : "previous"} response, {time.format(base.at)}</span>
        {base.kept ? <Button size="sm" variant="secondary" onClick={() => keepBaseline(tabId, false)}>Compare with the previous one</Button> : <Button size="sm" variant="secondary" title="Compare every later response with the one shown now" onClick={() => keepBaseline(tabId, true)}>Keep this response to compare</Button>}
      </div>
      <dl className={s.facts}>{facts.map(([name, a, b]) => <div key={name} data-same={a === b || undefined}><dt>{name}</dt><dd>{a === b ? b : <><s>{a}</s> {b}</>}</dd></div>)}</dl>
      {!result ? <Empty title="Only complete JSON can be compared" /> : !result.changes.length ? <Empty title="Same content"><span>Nothing in the body changed.</span></Empty> : (
        <ul className={s.list} aria-label="Changes">
          {result.changes.map((c, i) => (
            <li key={i}><span className={s.kind} data-kind={c.kind}>{WORD[c.kind]}</span><div className="selectable"><strong>{c.path}</strong><p>{c.before !== undefined && <del>{c.before}</del>}{c.after !== undefined && <ins>{c.after}</ins>}</p></div></li>
          ))}
          {result.more && <li className={s.more}>Only the first {result.changes.length} changes are shown.</li>}
        </ul>
      )}
    </div>
  );
}
