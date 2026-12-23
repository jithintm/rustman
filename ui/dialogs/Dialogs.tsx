import { useEffect } from "react";
import { api } from "@/api";
import { installUpdate, notify, useStore } from "@/store";
import { CodeDialog } from "./CodeDialog";
import { CollectionDialog } from "./CollectionDialog";
import { ConfirmDialog } from "./ConfirmDialog";
import { EnvironmentsDialog } from "./EnvironmentsDialog";
import { ImportDialog } from "./ImportDialog";
import { RunnerDialog } from "./RunnerDialog";
import { SaveDialog } from "./SaveDialog";
import { SettingsDialog } from "./SettingsDialog";
import { ThemePanel } from "@/theme/ThemePanel";

let checked = false;

export function Dialogs() {
  const dialog = useStore((s) => s.dialog);

  // Once per launch, and silent unless there is something newer.
  useEffect(() => {
    if (checked) return;
    const timer = setTimeout(() => {
      checked = true;
      if (!useStore.getState().settings.checkUpdates) return;
      api.checkUpdate().then((u) => u.newer && notify(`Version ${u.latest} is available`, `You have ${u.current}.`, undefined, { label: "Update and restart", run: () => void installUpdate(u.latest) }), () => {});
    }, 5000);
    return () => clearTimeout(timer);
  }, []);

  switch (dialog?.kind) {
    case "environments": return <EnvironmentsDialog key={dialog.id ?? ""} id={dialog.id} />;
    case "settings": return <SettingsDialog />;
    case "themes": return <ThemePanel />;
    case "import": return <ImportDialog />;
    case "code": return <CodeDialog />;
    case "save": return <SaveDialog key={dialog.tabId} tabId={dialog.tabId} />;
    case "runner": return <RunnerDialog key={dialog.targetId} targetId={dialog.targetId} />;
    case "collection": return <CollectionDialog key={dialog.id} id={dialog.id} />;
    case "confirm": return <ConfirmDialog {...dialog} />;
    default: return null;
  }
}
