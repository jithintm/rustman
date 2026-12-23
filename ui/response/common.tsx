import { useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { Tooltip } from "@/components/arc/tooltip/tooltip";
import type { Copy01Icon } from "@hugeicons/core-free-icons";
import { notify } from "@/store";
import s from "./ResponsePane.module.css";

export async function copy(text: string, what = "Copied") {
  try { await navigator.clipboard.writeText(text); notify(what); } catch (e) { notify("Could not copy", String(e)); }
}

export function Masked({ value }: { value: string }) {
  const [shown, setShown] = useState(false);
  return (
    <>
      {shown ? value : "••••••••"}{" "}
      <button type="button" className={s.link} aria-pressed={shown} onClick={() => setShown(!shown)}>{shown ? "Hide" : "Reveal"}</button>
    </>
  );
}

/** A value that copies itself on click and says so in place. */
export function CopyValue({ value }: { value: string }) {
  const [done, setDone] = useState(false);
  useEffect(() => { if (!done) return; const t = setTimeout(() => setDone(false), 1200); return () => clearTimeout(t); }, [done]);
  return (
    <button type="button" className={s.value} title="Copy value" onClick={() => navigator.clipboard.writeText(value).then(() => setDone(true), (e) => notify("Could not copy", String(e)))}>
      <span>{value}</span>{done && <em role="status">Copied</em>}
    </button>
  );
}

export function Action({ label, icon, ...props }: { label: string; icon: typeof Copy01Icon; onClick: () => void; "aria-pressed"?: boolean; disabled?: boolean }) {
  return <Tooltip content={label}><Button size="sm" variant="ghost" iconOnly aria-label={label} {...props}><Icon icon={icon} /></Button></Tooltip>;
}

export const Empty = ({ title, children }: { title: string; children?: ReactNode }) => (
  <div className={s.empty}><strong>{title}</strong>{children}</div>
);
