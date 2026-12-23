import { useRef } from "react";
import { Button } from "@/components/arc/button/button";
import { setDialog } from "@/store";
import type { DialogState } from "@/types";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

export function ConfirmDialog({ title, message, action, onConfirm }: Extract<DialogState, { kind: "confirm" }>) {
  const cancel = useRef<HTMLButtonElement>(null);
  return (
    <Shell title={title} width={400} focus={cancel}>
      <div className={s.scroll}>{message}</div>
      <div className={s.footer}>
        <Button ref={cancel} size="sm" variant="secondary" onClick={() => setDialog(null)}>Cancel</Button>
        {/* Close first: the action may open another dialog. */}
        <Button size="sm" variant="danger" onClick={() => { setDialog(null); onConfirm(); }}>{action}</Button>
      </div>
    </Shell>
  );
}
