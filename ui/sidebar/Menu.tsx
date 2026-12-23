import { useCallback, useRef, useState, type ReactNode } from "react";
import * as Dropdown from "@radix-ui/react-dropdown-menu";
import { Tick02Icon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import styles from "./Sidebar.module.css";

export type MenuEntry = { label: string; onSelect: () => void; danger?: boolean; disabled?: boolean; checked?: boolean } | "separator";
/** A point for pointer events, an element for keyboard and button triggers. */
export type OpenMenu = (at: { x: number; y: number } | Element, items: MenuEntry[]) => void;
/** Where a contextmenu event should open: at the pointer, or on the row when the keyboard raised it. */
export const menuPoint = (e: { clientX: number; clientY: number }, row: Element) => (e.clientX || e.clientY ? { x: e.clientX, y: e.clientY } : row);

/** One menu shared by the whole sidebar, so long lists don't mount one per row. */
export function useMenu(): [ReactNode, OpenMenu] {
  const [menu, setMenu] = useState<{ key: number; x: number; y: number; width?: number; items: MenuEntry[] } | null>(null);
  const from = useRef<HTMLElement | null>(null), pending = useRef<(() => void) | null>(null), outside = useRef(false), count = useRef(0);
  /** The button whose menu is showing, so pressing it again closes. */
  const toggle = useRef<Element | null>(null);
  const open = useCallback<OpenMenu>((at, items) => {
    if (at instanceof HTMLButtonElement && toggle.current === at) { toggle.current = null; return setMenu(null); }
    toggle.current = at instanceof HTMLButtonElement ? at : null;
    from.current = at instanceof HTMLElement ? at : (document.activeElement as HTMLElement | null);
    pending.current = null; outside.current = false;
    const box = at instanceof Element ? at.getBoundingClientRect() : null;
    setMenu({ key: ++count.current, items, x: box ? box.left : (at as { x: number }).x, y: box ? box.bottom : (at as { y: number }).y, width: box?.width });
  }, []);
  const node = menu && (
    <Dropdown.Root key={menu.key} open modal={false} onOpenChange={(next) => { if (!next) { toggle.current = null; setMenu(null); } }}>
      <Dropdown.Trigger asChild><span aria-hidden="true" tabIndex={-1} style={{ position: "fixed", left: menu.x, top: menu.y, width: menu.width ?? 0, height: 0 }} /></Dropdown.Trigger>
      <Dropdown.Portal>
        <Dropdown.Content className={styles.menu} align="start" sideOffset={2} collisionPadding={8} style={{ minWidth: Math.max(180, menu.width ?? 0) }}
          onInteractOutside={(e) => { if (toggle.current?.contains(e.target as Node)) e.preventDefault(); else outside.current = true; }}
          // Actions run after focus is back, so a rename input or dialog they open keeps it.
          onCloseAutoFocus={(e) => { e.preventDefault(); if (menu.key !== count.current) return; if (!outside.current) from.current?.focus({ preventScroll: true }); const run = pending.current; pending.current = null; run?.(); }}>
          {menu.items.map((item, i) => item === "separator" ? <Dropdown.Separator key={i} className={styles.menuLine} /> : (
            <Dropdown.Item key={i} className={item.danger ? `${styles.menuItem} ${styles.danger}` : styles.menuItem} disabled={item.disabled} onSelect={() => { pending.current = item.onSelect; }}>
              <span className={styles.truncate}>{item.label}</span>{item.checked && <Icon icon={Tick02Icon} size={14} />}
            </Dropdown.Item>
          ))}
        </Dropdown.Content>
      </Dropdown.Portal>
    </Dropdown.Root>
  );
  return [node, open];
}
