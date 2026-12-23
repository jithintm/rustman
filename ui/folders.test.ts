import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Collection, Synced } from "@/types";

const api = vi.hoisted(() => ({ loadState: vi.fn(), saveState: vi.fn(async () => {}), setIcon: vi.fn(async () => {}), folderSync: vi.fn(), folderStamps: vi.fn(async (p: string[]) => p.map(() => "1")), folderStop: vi.fn(async () => {}), folderOpen: vi.fn() }));
const picked = vi.hoisted(() => ({ path: "/x/c" as string | null }));
vi.mock("./api", () => ({ api, onStream: () => {}, pickFolder: async () => picked.path }));

let s: typeof import("./store"), f: typeof import("./folders"), make: typeof import("./lib/make");
const st = () => s.useStore.getState(), c = () => st().collections[0];
const answer = (collection: Collection, over: Partial<Synced> = {}): Synced => ({ collection, changed: false, notes: [], removed: [], ...over });
beforeEach(async () => {
  vi.resetModules(); api.folderSync.mockReset(); api.folderOpen.mockReset(); api.saveState.mockClear();
  make = await import("./lib/make"); s = await import("./store"); f = await import("./folders");
  const items = ["a", "b"].map((name) => ({ ...make.request({ name }), kind: "request" as const }));
  api.loadState.mockResolvedValue({ warning: null, state: { version: 2, collections: [{ ...make.collection("C"), folder: "/x/c", items }], environments: [], activeEnvId: null, history: [], settings: make.settings(), session: { tabs: [], activeTabId: null }, network: make.network() } });
  await s.load();
});

describe("folders", () => {
  it("rests when nothing changed, and saves our own file first when something did", async () => {
    api.folderSync.mockImplementation(async (x: Collection) => { expect(st().collections).toContain(x); return answer(x); });
    await f.syncFolders(); await f.syncFolders();
    expect(api.folderSync).toHaveBeenCalledTimes(1);
    s.rename(c().items[0].id, "z");
    api.folderSync.mockImplementation(async (x: Collection) => { expect(api.saveState).toHaveBeenCalled(); return answer(x); });
    await f.syncFolders();
    expect(api.folderSync).toHaveBeenCalledTimes(2);
  });
  it("never overwrites an edit made during a sync", async () => {
    api.folderSync.mockImplementationOnce(async (x: Collection) => { s.rename(x.items[0].id, "edited"); return answer({ ...x, name: "From disk" }, { changed: true, notes: ["too early"] }); })
      .mockImplementationOnce(async (x: Collection) => answer({ ...x, name: "From disk" }, { changed: true }))
      .mockImplementation(async (x: Collection) => answer(x));
    await f.syncFolders();
    expect([c().name, c().items[0].name]).toEqual(["From disk", "edited"]);
    expect(st().notices).toEqual([]);
    expect(api.folderSync).toHaveBeenCalledTimes(3);
  });
  it("undo brings back what was deleted in the folder, as something new", async () => {
    const old = c().items[0].id;
    api.folderSync.mockImplementationOnce(async (x: Collection) => answer({ ...x, items: x.items.slice(1) }, { changed: true, removed: ["a"] })).mockImplementation(async (x: Collection) => answer(x));
    await f.syncFolders();
    expect(c().items.map((i) => i.name)).toEqual(["b"]);
    st().notices.find((n) => n.undo)!.undo!();
    expect(c().items.map((i) => i.name)).toEqual(["b", "a"]); expect(c().items[1].id).not.toBe(old);
  });
  it("says once that the folder is missing, and is well again when it is back", async () => {
    api.folderSync.mockRejectedValue("The folder is not there");
    await f.syncFolders(); s.rename(c().items[0].id, "z"); await f.syncFolders();
    expect(st().notices).toHaveLength(1); expect(st().folderProblems[c().id]).toMatch(/not there/);
    api.folderSync.mockImplementation(async (x: Collection) => answer(x)); api.folderStamps.mockResolvedValueOnce(["2"]);
    await f.syncFolders();
    expect(st().folderProblems).toEqual({});
  });
  it("does not add a collection twice", async () => {
    expect(await f.openFolder()).toBe(true); expect(api.folderOpen).not.toHaveBeenCalled();
    await f.stopFolder(c().id);
    picked.path = "/y/c"; api.folderOpen.mockResolvedValue(answer({ ...c(), folder: "/y/c" }));
    expect(await f.openFolder()).toBe(true);
    expect(st().collections).toHaveLength(1); expect(c().folder).toBe("/y/c");
  });
});
