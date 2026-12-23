import { describe, expect, it } from "vitest";
import { contrast, fromLch, mix, readable, toLch, worst } from "./color";
import { LOOKS } from "./looks";
import { chromeOf, CODE, findLook, readLook, tokens, type Look, type Mode } from "./theme";

describe("colour", () => {
  it("round-trips", () => { for (const c of ["#ff0000", "#1e1e2e", "#89b4fa", "#ffffff", "#000000", "#7f7f7f"]) expect(fromLch(toLch(c))).toBe(c); });
  it("measures contrast", () => { expect(contrast("#ffffff", "#000000")).toBeCloseTo(21); expect(mix("#000000", "#ffffff", 1)).toBe("#ffffff"); });
  it("makes any colour readable", () => { for (const bg of ["#ffffff", "#ffff00", "#1a1b26", "#767676"]) expect(worst(readable("#888888", [bg], 4.5), [bg])).toBeGreaterThanOrEqual(4.5); });
});
const wild: Look[] = [["#ffff00"], ["#000000"], ["#ffffff"], ["#ff0000", "#00ff00", "#0000ff"]].flatMap((colors, i) => [0, 100].map((strength) => ({ id: `w${i}`, name: "w", colors, angle: 0, strength, grain: 50, light: { accent: "#ffff00" }, dark: { accent: "#000033" } })));
describe.each([...LOOKS, ...wild].flatMap((l) => (["light", "dark"] as Mode[]).map((m) => [`${l.name} ${l.colors} ${l.strength} ${m}`, l, m] as const)))("%s", (_, look, mode) => {
  const { vars, dark } = tokens(look, mode), stops = chromeOf(look, mode);
  it("reads everywhere", () => {
    expect(dark).toBe(mode === "dark");
    const back = [vars.surface, vars["surface-muted"]];
    for (const k of ["foreground", "text-secondary", "text-muted", "link-accent", "danger", ...CODE.map((c) => `tone-${c}`)]) expect(worst(vars[k], back), k).toBeGreaterThanOrEqual(4.5);
    for (const k of ["side-foreground", "side-text-secondary", "side-text-muted", "side-accent", ...CODE.map((c) => `side-${c}`)]) expect(worst(vars[k], stops), k).toBeGreaterThanOrEqual(4.5);
    expect(contrast(vars.accent, vars["accent-foreground"])).toBeGreaterThanOrEqual(4.5);
  });
});
describe("saved themes", () => {
  it("have unique ids and a fallback", () => { expect(new Set(LOOKS.map((l) => l.id)).size).toBe(LOOKS.length); expect(findLook("gone", []).id).toBe(LOOKS[0].id); });
  it("survive copy and paste, and refuse nonsense", () => {
    for (const l of LOOKS) expect(readLook(JSON.parse(JSON.stringify(l)), l.id)).toEqual(l);
    expect(readLook({ colors: ["red; }"] }, "x")).toBeNull(); expect(readLook(null, "x")).toBeNull();
    expect(readLook({ colors: ["#123456"], angle: "x", grain: 9e9, dark: { text: "url(x)", chrome: [1] } }, "x")).toMatchObject({ angle: 160, grain: 100, dark: {} });
  });
});
