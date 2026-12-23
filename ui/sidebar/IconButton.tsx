import type { IconSvgElement } from "@hugeicons/react";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { Tooltip } from "@/components/arc/tooltip/tooltip";

export function IconButton({ label, icon, onClick, disabled, pressed }: { label: string; icon: IconSvgElement; onClick: () => void; disabled?: boolean; pressed?: boolean }) {
  return (
    <Tooltip content={label} side="bottom">
      <Button iconOnly size="sm" variant="ghost" aria-label={label} onClick={onClick} disabled={disabled} aria-pressed={pressed}><Icon icon={icon} /></Button>
    </Tooltip>
  );
}
