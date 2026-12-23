import { useEffect } from "react";
import { api, openLink } from "@/api";
import { findReplaced, installUpdate, notify, useStore } from "@/store";
import { CodeDialog } from "./CodeDialog";
import { CollectionDialog } from "./CollectionDialog";
import { ConfirmDialog } from "./ConfirmDialog";
import { CookiesDialog } from "./CookiesDialog";
import { EnvironmentsDialog } from "./EnvironmentsDialog";
import { ImportDialog } from "./ImportDialog";
import { NetworkDialog } from "./NetworkDialog";
import { RunnerDialog } from "./RunnerDialog";
import { SaveDialog } from "./SaveDialog";
import { SettingsDialog } from "./SettingsDialog";
import { ThemePanel } from "@/theme/ThemePanel";

/** The version that failed to install, so it is reported once. */
let failed = "";

export function Dialogs() {
  const dialog = useStore((s) => s.dialog);

  // Updates install while you work. Nothing is said until one is ready, or needs a hand.
  useEffect(() => {
    const look = async () => {
      if (!useStore.getState().settings.checkUpdates || useStore.getState().update) return;
      const found = await api.checkUpdate().catch(() => null);
      if (!found?.newer || failed === found.latest) return;
      try { await installUpdate(found.latest); } catch (e) {
        failed = found.latest;
        notify(`Version ${found.latest} could not be installed`, String(e), undefined, { label: "View release", run: () => void openLink(found.url) });
      }
    };
    const replaced = () => void findReplaced().catch(() => {});
    const first = setTimeout(() => void look(), 5000), again = setInterval(() => void look(), 6 * 3600_000), disk = setInterval(replaced, 15_000);
    return () => { clearTimeout(first); clearInterval(again); clearInterval(disk); };
  }, []);

  switch (dialog?.kind) {
    case "environments": return <EnvironmentsDialog key={dialog.id ?? ""} id={dialog.id} />;
    case "settings": return <SettingsDialog />;
    case "themes": return <ThemePanel />;
    case "import": return <ImportDialog dropped={dialog.files} />;
    case "code": return <CodeDialog />;
    case "save": return <SaveDialog key={dialog.tabId} tabId={dialog.tabId} />;
    case "runner": return <RunnerDialog key={dialog.targetId} targetId={dialog.targetId} />;
    case "collection": return <CollectionDialog key={dialog.id} id={dialog.id} start={dialog.view} />;
    case "cookies": return <CookiesDialog />;
    case "network": return <NetworkDialog />;
    case "confirm": return <ConfirmDialog {...dialog} />;
    default: return null;
  }
}
