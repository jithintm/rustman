import { useEffect } from "react";
import { Cancel01Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { dismiss, useStore, type Notice as Data } from "@/store";
import styles from "./Notice.module.css";

function Item({ notice }: { notice: Data }) {
  useEffect(() => {
    if (notice.description && !notice.undo) return;
    const t = setTimeout(() => dismiss(notice), notice.undo ? 8000 : 3500);
    return () => clearTimeout(t);
  }, [notice]);
  return (
    <div className={styles.notice}>
      <div><strong>{notice.title}</strong>{notice.description && <p className="selectable">{notice.description}</p>}</div>
      {notice.undo && <Button size="sm" variant="secondary" onClick={() => { dismiss(notice); notice.undo!(); }}>Undo</Button>}
      {notice.action && <Button size="sm" onClick={() => { dismiss(notice); notice.action!.run(); }}>{notice.action.label}</Button>}
      <Button size="sm" variant="ghost" iconOnly aria-label="Dismiss" onClick={() => dismiss(notice)}><Icon icon={Cancel01Icon} size={14} /></Button>
    </div>
  );
}
const keys = new WeakMap<Data, number>();
let next = 0;
const keyOf = (n: Data) => { if (!keys.has(n)) keys.set(n, next++); return keys.get(n); };

/** Bottom right. Arc's toast has no action slot, and deletes need an undo. */
export function Notice() {
  const notices = useStore((s) => s.notices);
  return <div className={styles.stack} role="status">{notices.map((n) => <Item key={keyOf(n)} notice={n} />)}</div>;
}
