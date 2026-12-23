import { useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { Button } from "@/components/arc/button/button";
import { Dialog, DialogContent } from "@/components/arc/dialog/dialog";
import { dismiss, setDialog, useStore } from "@/store";
import s from "./dialogs.module.css";

interface Props { title: string; description?: string; width?: number; tall?: boolean; focus?: RefObject<HTMLElement | null>; children: ReactNode }

/** The Arc dialog plus what it cannot know: sizing, and where focus came from, since nothing here has a Radix trigger. */
export function Shell({ title, description, width = 480, tall, focus, children }: Props) {
  const [opener] = useState(() => document.activeElement as HTMLElement | null);
  // The app's notice cannot be clicked while a modal is open, so an undo raised meanwhile is offered here too, left of where that notice floats.
  const [earlier] = useState(() => useStore.getState().notices);
  const notice = useStore((s) => s.notices.findLast((n) => n.undo && !earlier.includes(n)));
  return (
    <Dialog open onOpenChange={(open) => !open && setDialog(null)}>
      <DialogContent title={title} description={description} className={`${s.content} ${tall ? s.tall : ""}`} style={{ "--width": `${width}px` } as CSSProperties}
        {...(description ? {} : { "aria-describedby": undefined })}
        // Escape belongs to an open editor search panel or a rename field before it belongs to the dialog.
        onEscapeKeyDown={(e) => { if (document.activeElement?.closest("[data-keeps-escape], .cm-panel, .cm-tooltip")) e.preventDefault(); }}
        onOpenAutoFocus={(e) => { e.preventDefault(); (focus?.current ?? (e.currentTarget as HTMLElement)).focus(); }}
        onCloseAutoFocus={(e) => { e.preventDefault(); if (!useStore.getState().dialog && opener?.isConnected) opener.focus(); }}>
        {children}
        {notice && (
          <div className={s.footer} style={{ justifyContent: "flex-start" }} role="status">
            <span className={s.muted}>{notice.title}</span>
            <Button size="sm" variant="secondary" onClick={() => { dismiss(notice); notice.undo!(); }}>Undo</Button>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
