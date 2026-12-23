import { memo, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { Add01Icon, Cancel01Icon, Delete02Icon, DiceIcon, Remove01Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/arc/popover/popover";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { Slider } from "@/components/arc/slider/slider";
import { uid } from "@/lib/make";
import { notify, patchSettings, setDialog, useStore } from "@/store";
import type { Settings } from "@/types";
import { fromLch, toLch } from "./color";
import { LOOKS } from "./looks";
import { CODE, findLook, paletteOf, readLook, tokens, type Look, type Mode, type Palette } from "./theme";
import { Picker } from "./Picker";
import { Wheel } from "./Wheel";
import s from "./theme.module.css";

const PARTS: [keyof Palette, string][] = [["accent", "Accent"], ["surface", "Work area"], ["text", "Text"], ["green", "Strings"], ["sky", "Names"], ["amber", "Numbers"], ["violet", "Keywords"], ["rose", "Errors"], ["teal", "Other"]];

const Card = memo(function Card({ look, mode, active }: { look: Look; mode: Mode; active: boolean }) {
  const vars = useMemo(() => tokens(look, mode).vars, [look, mode]);
  const style = { "--c": vars.chrome, "--g": vars.grain, "--s": vars.surface, "--a": vars.accent, "--t": vars["text-secondary"], "--1": vars["tone-sky"], "--2": vars["tone-green"], "--3": vars["tone-amber"], "--l": vars["side-text-secondary"] } as CSSProperties;
  return (
    <button type="button" role="radio" aria-checked={active} className={s.card} onClick={() => patchSettings({ look: look.id })}>
      <span className={s.mini} style={style} aria-hidden="true"><i /><i /><i /><span><b /><u /><u /><u /></span></span>
      <span className={s.name}>{look.name}</span>
    </button>
  );
});

function Swatch({ label, color, ideas, onChange, reset }: { label: string; color: string; ideas: string[]; onChange: (hex: string) => void; reset?: () => void }) {
  return (
    <Popover>
      <PopoverTrigger className={s.swatch} aria-label={`${label}, ${color}`}><span style={{ background: color }} />{label}</PopoverTrigger>
      <PopoverContent side="left" className={s.picker} aria-label={label}>
        <Picker value={color} onChange={onChange} ideas={ideas} />
        {reset && <Button size="sm" variant="ghost" onClick={reset}>Use the automatic color</Button>}
      </PopoverContent>
    </Popover>
  );
}

/** Floats beside the work instead of covering it, so every change is seen on the real app. */
export function ThemePanel() {
  const settings = useStore((st) => st.settings), look = findLook(settings.look, settings.looks), own = settings.looks.some((l) => l.id === look.id);
  const panel = useRef<HTMLDivElement>(null), [opener] = useState(() => document.activeElement as HTMLElement | null);
  const [system, setSystem] = useState(() => matchMedia("(prefers-color-scheme: dark)").matches);
  const mode: Mode = settings.theme === "system" ? (system ? "dark" : "light") : settings.theme;
  const [view, setView] = useState<"browse" | "customize">("browse");
  const close = () => setDialog(null);
  useEffect(() => {
    const query = matchMedia("(prefers-color-scheme: dark)"), on = () => setSystem(query.matches);
    query.addEventListener("change", on);
    panel.current?.focus();
    return () => { query.removeEventListener("change", on); if (opener?.isConnected) opener.focus(); };
  }, [opener]);

  /** A built-in theme is never changed: the first edit makes your own copy. */
  const edit = (patch: Partial<Look>) => {
    // Read now, not at render: a fast drag sends several edits before the next one.
    const { looks, look: id } = useStore.getState().settings, from = findLook(id, looks);
    if (looks.includes(from)) return patchSettings({ looks: looks.map((l) => (l === from ? { ...l, ...patch } : l)) });
    const mine = { ...from, ...patch, id: uid(), name: patch.name ?? `My ${from.name}` };
    patchSettings({ looks: [...looks, mine], look: mine.id });
  };
  const add = (made: Look) => patchSettings({ looks: [...useStore.getState().settings.looks, made], look: made.id });
  // Picking gradient colours takes over from the fixed window colours a classic theme has.
  const setColors = (colors: string[]) => { const { chrome: _, ...light } = look.light, { chrome: __, ...dark } = look.dark; edit({ colors, light, dark }); };
  const setPart = (part: keyof Palette, color?: string) => { const { [part]: _, ...rest } = look[mode]; edit({ [mode]: color ? { ...rest, [part]: color } : rest }); };
  const shuffle = () => {
    const h = Math.random() * 360, by = 35 + Math.random() * 70, count = 2 + Math.round(Math.random());
    const last = look.name === "Surprise" ? look.id : null;
    if (last) patchSettings({ looks: settings.looks.filter((l) => l.id !== last) });
    add({ id: uid(), name: "Surprise", colors: Array.from({ length: count }, (_, i) => fromLch({ l: 0.62 + Math.random() * 0.14, c: 0.12 + Math.random() * 0.1, h: (h + by * i) % 360 })), angle: Math.round(Math.random() * 36) * 10, strength: 45 + Math.round(Math.random() * 35), grain: 15, light: {}, dark: {} });
  };
  const remove = () => {
    const at = settings.looks.findIndex((l) => l.id === look.id);
    patchSettings({ looks: settings.looks.filter((l) => l.id !== look.id), look: LOOKS[0].id });
    notify(`Deleted ${look.name}`, undefined, () => { const now = useStore.getState().settings.looks; patchSettings({ looks: [...now.slice(0, at), look, ...now.slice(at)], look: look.id }); });
  };
  const paste = async () => {
    try {
      const made = readLook(JSON.parse(await navigator.clipboard.readText()), uid());
      if (made) add(made); else notify("That is not a theme", "Copy one with Copy theme, then try again.");
    } catch { notify("That is not a theme", "Copy one with Copy theme, then try again."); }
  };
  const share = () => { const { id: _, ...rest } = look; navigator.clipboard.writeText(JSON.stringify(rest, null, 2)).then(() => notify("Copied theme"), (e) => notify("Could not copy", String(e))); };
  const palette = paletteOf(look, mode), ideas = [...new Set([...look.colors, palette.accent, ...CODE.map((c) => palette[c])])].slice(0, 6);
  const cards = (looks: Look[], label: string) => <div className={s.cards} role="radiogroup" aria-label={label}>{looks.map((l) => <Card key={l.id} look={l} mode={mode} active={l.id === look.id} />)}</div>;

  return (
    <div ref={panel} className={s.panel} role="dialog" aria-label="Themes" tabIndex={-1} onKeyDown={(e) => { if (e.key === "Escape" && !e.defaultPrevented) close(); }}>
      <header className={s.head}>
        <h2>Themes</h2>
        <SegmentedControl label="Appearance" value={settings.theme} onValueChange={(theme) => patchSettings({ theme: theme as Settings["theme"] })} options={[{ value: "system", label: "Auto" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" }]} />
        <Button iconOnly size="sm" variant="ghost" aria-label="Close" onClick={close}><Icon icon={Cancel01Icon} size={16} /></Button>
      </header>
      <div className={s.views}><SegmentedControl label="View" value={view} onValueChange={(v) => setView(v as typeof view)} options={[{ value: "browse", label: "Browse" }, { value: "customize", label: "Customize" }]} />
        <Button size="sm" variant="ghost" onClick={shuffle}><Icon icon={DiceIcon} size={14} />Surprise me</Button></div>
      {view === "browse" ? <div className={s.body}>
        {settings.looks.length > 0 && <><h3>Yours</h3>{cards(settings.looks, "Your themes")}</>}
        <h3>Gradients</h3>{cards(LOOKS.filter((l) => !l.dark.chrome), "Gradient themes")}
        <h3>Classics</h3>{cards(LOOKS.filter((l) => l.dark.chrome), "Classic themes")}
      </div>
      : <div className={s.editor}>
        <div className={s.title}>
          <input className={s.rename} value={look.name} aria-label="Theme name" maxLength={40} spellCheck={false} onChange={(e) => edit({ name: e.target.value })} />
          {own && <Button iconOnly size="sm" variant="ghost" aria-label="Delete theme" title="Delete theme" onClick={remove}><Icon icon={Delete02Icon} size={16} /></Button>}
        </div>
        <div className={s.mixer}>
          <Wheel colors={look.colors} onChange={setColors} />
          <div className={s.stops}>
            {look.colors.map((c, i) => (
              <div key={i} className={s.stop}>
                <Swatch label={`Color ${i + 1}`} color={c} ideas={ideas} onChange={(hex) => setColors(look.colors.map((x, k) => (k === i ? hex : x)))} />
                {look.colors.length > 1 && <Button iconOnly size="sm" variant="ghost" aria-label={`Remove color ${i + 1}`} onClick={() => setColors(look.colors.filter((_, k) => k !== i))}><Icon icon={Remove01Icon} size={14} /></Button>}
              </div>
            ))}
            {look.colors.length < 3 && <Button size="sm" variant="ghost" onClick={() => { const last = toLch(look.colors.at(-1)!); setColors([...look.colors, fromLch({ ...last, c: Math.max(0.1, last.c), h: (last.h + 60) % 360 })]); }}><Icon icon={Add01Icon} size={14} />Add color</Button>}
          </div>
        </div>
        <Slider label="Vividness" value={look.strength} onValueChange={(strength) => { const { chrome: _, ...light } = look.light, { chrome: __, ...dark } = look.dark; edit({ strength, light, dark }); }} format={(n) => `${n}%`} />
        <Slider label="Grain" value={look.grain} onValueChange={(grain) => edit({ grain })} format={(n) => `${n}%`} />
        <Slider label="Direction" value={look.angle} max={360} step={5} onValueChange={(angle) => edit({ angle })} format={(n) => `${n}°`} />
        <h3>Colors in {mode} mode</h3>
        <div className={s.parts}>{PARTS.map(([part, label]) => <Swatch key={part} label={label} color={palette[part]} ideas={ideas} onChange={(hex) => setPart(part, hex)} reset={look[mode][part] ? () => setPart(part) : undefined} />)}</div>
        <div className={s.actions}><Button size="sm" variant="secondary" onClick={share}>Copy theme</Button><Button size="sm" variant="secondary" onClick={() => void paste()}>Paste theme</Button></div>
      </div>}
    </div>
  );
}
