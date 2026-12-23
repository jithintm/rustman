import { memo, useState } from "react";
import { Add01Icon, PaintBoardIcon, Settings01Icon, SidebarLeftIcon, UnfoldMoreIcon } from "@hugeicons/core-free-icons";
import { command } from "@/App";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { restart, setActiveEnv, setDialog, useStore } from "@/store";
import { HistoryList } from "./History";
import { IconButton } from "./IconButton";
import { useMenu, type OpenMenu } from "./Menu";
import { OpenTabs } from "./OpenTabs";
import { Tree } from "./Tree";
import styles from "./Sidebar.module.css";

function EnvPicker({ openMenu }: { openMenu: OpenMenu }) {
  const environments = useStore((s) => s.environments), activeId = useStore((s) => s.activeEnvId);
  const active = environments.find((e) => e.id === activeId);
  return (
    <button type="button" className={styles.env} aria-haspopup="menu" aria-label={`Environment: ${active?.name ?? "No environment"}`}
      onClick={(e) => openMenu(e.currentTarget, [
        ...environments.map((env) => ({ label: env.name || "Untitled environment", checked: env.id === activeId, onSelect: () => setActiveEnv(env.id) })),
        { label: "No environment", checked: !active, onSelect: () => setActiveEnv(null) },
        "separator",
        { label: "Manage environments", onSelect: () => setDialog({ kind: "environments" }) },
      ])}>
      <span className={active ? styles.truncate : `${styles.truncate} ${styles.muted}`}>{active ? active.name || "Untitled environment" : "No environment"}</span>
      <Icon icon={UnfoldMoreIcon} size={14} />
    </button>
  );
}

/** Memoised: the app renders on every keystroke, and the tree can hold thousands of rows. */
export const Sidebar = memo(function Sidebar() {
  const open = useStore((s) => s.settings.sidebarOpen);
  const ready = useStore((s) => !!s.update?.ready), version = useStore((s) => s.update?.version);
  const [view, setView] = useState("collections"), [find, setFind] = useState(""), [past, setPast] = useState("");
  const [menu, openMenu] = useMenu();
  return (
    <nav className={styles.sidebar} aria-label="Sidebar">
      <div className={styles.strip} data-tauri-drag-region>
        <IconButton label={open ? "Hide sidebar" : "Keep sidebar open"} icon={SidebarLeftIcon} onClick={() => command("sidebar")} />
        <IconButton label="New request (⌘T)" icon={Add01Icon} onClick={() => command("new-tab")} />
      </div>
      <EnvPicker openMenu={openMenu} />
      <OpenTabs openMenu={openMenu} />
      <div className={styles.switch}>
        <SegmentedControl fullWidth label="Sidebar view" value={view} onValueChange={setView} options={[{ value: "collections", label: "Collections" }, { value: "history", label: "History" }]} />
      </div>
      {view === "collections" ? <Tree query={find} setQuery={setFind} openMenu={openMenu} /> : <HistoryList query={past} setQuery={setPast} />}
      {ready && <div className={styles.update} role="status"><span>Update ready{version && <small>{version}</small>}</span><button type="button" onClick={() => void restart()}>Restart</button></div>}
      <div className={styles.footer}>
        <Button size="sm" variant="ghost" onClick={() => command("settings")}><Icon icon={Settings01Icon} /> Settings</Button>
        <IconButton label="Themes" icon={PaintBoardIcon} onClick={() => command("themes")} />
      </div>
      {menu}
    </nav>
  );
});
