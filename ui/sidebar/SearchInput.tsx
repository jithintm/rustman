import { Search01Icon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import styles from "./Sidebar.module.css";

export function SearchInput({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
  return (
    <div className={styles.search}>
      <Icon icon={Search01Icon} size={14} />
      <input type="search" aria-label={label} placeholder="Search" value={value} spellCheck={false} autoComplete="off" autoCorrect="off" autoCapitalize="off"
        onChange={(e) => onChange(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape" && value) { e.preventDefault(); onChange(""); } }} />
    </div>
  );
}
