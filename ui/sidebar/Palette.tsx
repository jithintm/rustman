import { useMemo } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { command } from "@/App";
import { api } from "@/api";
import { CommandPalette, type CommandItem } from "@/components/arc/command-palette/command-palette";
import { title } from "@/lib/format";
import { Method } from "@/shared/Method";
import { notify, openSaved, selectTab, setActiveEnv, setPalette, useStore } from "@/store";
import type { Collection, Item } from "@/types";
import styles from "./Palette.module.css";

const COMMANDS: [id: string, label: string, shortcut?: string, keywords?: string[]][] = [
  ["new-tab", "New request", "⌘ T", ["tab"]], ["save", "Save request", "⌘ S"], ["import", "Import", "⌘ O", ["postman", "curl"]], ["code", "Generate code", "⌘ ⇧ C", ["curl", "snippet"]],
  ["environments", "Manage environments", "⌘ E", ["variables"]], ["themes", "Change theme", undefined, ["color", "gradient", "dark", "light", "appearance"]], ["settings", "Open settings", "⌘ ,", ["preferences"]], ["layout", "Toggle response layout", "⌘ ⇧ L", ["split", "stacked"]],
  ["sidebar", "Toggle sidebar", "⌘ \\", ["hide", "show"]], ["cookies", "Cookies", undefined, ["session", "jar"]], ["clear-cookies", "Clear cookies", undefined, ["session"]], ["network", "Proxy and certificates", undefined, ["network", "tls", "mtls", "client certificate"]],
];
function run(id: string) {
  if (id !== "clear-cookies") return void command(id);
  api.clearCookies().then(() => notify("Cleared cookies"), (e) => notify("Could not clear cookies", String(e)));
}

function entries(): { items: CommandItem[]; actions: Map<string, () => void> } {
  const { tabs, collections, environments, activeEnvId } = useStore.getState();
  const items: CommandItem[] = [], actions = new Map<string, () => void>();
  const add = (item: CommandItem, action: () => void) => { items.push(item); actions.set(item.id, action); };
  for (const t of tabs) add({ id: `tab:${t.id}`, group: "Open tabs", label: title(t.request), keywords: [t.request.url, t.request.method], icon: <Method request={t.request} /> }, () => selectTab(t.id));
  for (const [id, label, shortcut, keywords] of COMMANDS) add({ id: `command:${id}`, group: "Commands", label, shortcut, keywords }, () => run(id));
  const walk = (nodes: Item[], path: string[]) => {
    for (const node of nodes) {
      if (node.kind === "folder") walk(node.items, [...path, node.name]);
      else add({ id: `request:${node.id}`, group: "Requests", label: title(node), description: path.join(" / "), keywords: [node.url, node.method, ...path], icon: <Method request={node} /> }, () => openSaved(node.id));
    }
  };
  collections.forEach((c: Collection) => walk(c.items, [c.name]));
  for (const env of [...environments, { id: null, name: "No environment" }]) {
    add({ id: `env:${env.id}`, group: "Environments", label: env.id ? `Switch to ${env.name}` : env.name, description: env.id === activeEnvId ? "Active" : undefined, keywords: ["environment"] }, () => setActiveEnv(env.id));
  }
  return { items, actions };
}

/** Mounted only while open, so the list is built once per opening. */
function Results() {
  const { items, actions } = useMemo(entries, []);
  const choose = ({ id }: CommandItem) => {
    setPalette(false);
    // Next tick: a command may open a dialog, which must not fight this one over focus.
    setTimeout(() => actions.get(id)?.());
  };
  return <CommandPalette items={items} autoFocus label="Search requests and commands" placeholder="Search requests and commands" onSelect={choose} onClose={() => setPalette(false)} />;
}

export function Palette() {
  const open = useStore((s) => s.palette);
  return (
    <Dialog.Root open={open} onOpenChange={setPalette}>
      <Dialog.Portal>
        <Dialog.Overlay className={styles.overlay} />
        <Dialog.Content className={styles.palette} aria-describedby={undefined}>
          <Dialog.Title className="sr-only">Command palette</Dialog.Title>
          <Results />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
