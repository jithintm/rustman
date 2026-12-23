import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppData, HttpResponse, Request, StreamEvent } from "@/types";

let stream: (e: StreamEvent) => void = () => {};
const api = vi.hoisted(() => ({ loadState: vi.fn(), saveState: vi.fn(), httpSend: vi.fn(), grpcCall: vi.fn(), wsRun: vi.fn(), cancel: vi.fn(async () => {}), quit: vi.fn(), setIcon: vi.fn(), keepResponse: vi.fn(), keptResponse: vi.fn(), dropResponse: vi.fn(), setNetwork: vi.fn() }));
vi.mock("./api", () => ({ api, onStream: (fn: typeof stream) => { stream = fn; } }));

const wait = (ms = 0) => new Promise((r) => setTimeout(r, ms));
const response = (body = "{}") => ({ status: 200, totalMs: 5, body, headers: [] }) as unknown as HttpResponse;
let s: typeof import("./store"), make: typeof import("./lib/make");
const st = () => s.useStore.getState();
const names = () => st().collections[0].items.map((i) => i.name);
const undo = (title: RegExp) => { const n = st().notices.find((x) => title.test(x.title) && x.undo)!; s.dismiss(n); n.undo!(); };
const id = (name: string) => st().collections[0].items.find((i) => i.name === name)!.id;
const open = (over: Partial<Request>) => { s.openTab(make.request(over)); return st().activeTabId!; };

beforeEach(async () => {
  vi.resetModules(); vi.resetAllMocks();
  api.saveState.mockResolvedValue(undefined); api.setIcon.mockResolvedValue(undefined); api.setNetwork.mockResolvedValue(undefined); api.cancel.mockResolvedValue(undefined);
  make = await import("./lib/make"); s = await import("./store");
  const item = (name: string) => ({ ...make.request({ name, url: `https://${name}` }), kind: "request" as const });
  const state: AppData = {
    version: 2, collections: [{ ...make.collection("C"), auth: { ...make.auth("bearer"), token: "T" }, items: ["a", "b", "c", "d"].map(item) }],
    environments: [make.environment("Staging"), make.environment("Production")], activeEnvId: null, history: [], settings: make.settings(), session: { tabs: [], activeTabId: null }, network: make.network(),
  };
  state.activeEnvId = state.environments[0].id;
  api.loadState.mockResolvedValue({ state, warning: null });
  await s.load();
});

describe("undo", () => {
  it("puts back only the deleted item and keeps newer saves", () => {
    s.openSaved(id("a")); const tab = st().activeTabId!;
    s.removeAny(id("b"));
    s.patchRequest(tab, { url: "https://edited" }); s.saveTab(tab);
    undo(/Deleted b/);
    expect(names()).toEqual(["a", "b", "c", "d"]);
    expect(st().collections[0].items[0]).toMatchObject({ url: "https://edited" });
  });
  it("restores order whichever undo comes first", () => {
    s.removeAny(id("a")); s.removeAny(id("b"));
    undo(/Deleted a/); undo(/Deleted b/);
    expect(names()).toEqual(["a", "b", "c", "d"]);
  });
  it("still restores an item whose collection has gone", () => {
    s.removeAny(id("a")); s.removeAny(st().collections[0].id);
    undo(/Deleted a/);
    expect(names()).toEqual(["a"]);
  });
  it("survives other notices", () => {
    s.removeAny(id("a")); s.notify("Copied"); s.notify("Copied again");
    expect(st().notices.map((n) => n.title)).toEqual(["Deleted a", "Copied again"]);
  });
  it("keeps environment edits and history made since", async () => {
    const [staging, production] = st().environments;
    s.removeEnvironment(staging.id); s.patchEnvironment(production.id, { name: "Live" });
    undo(/environment/);
    expect(st().environments.map((e) => e.name)).toEqual(["Staging", "Live"]);
    expect(st().activeEnvId).toBe(staging.id);
    api.httpSend.mockResolvedValue(response());
    const t = open({ url: "https://1" });
    await s.send(t); s.clearHistory(); await s.send(t); undo(/history/);
    expect(st().history).toHaveLength(2);
  });
});

describe("tabs", () => {
  it("undo reopens the tab it names", () => {
    const a = open({ url: "https://A" }); s.openTab(); const b = st().activeTabId!;
    s.closeTab(a); s.closeTab(b); undo(/Closed a tab/);
    expect(st().activeTabId).toBe(a);
  });
  it("closing many keeps every unsaved draft, in order", () => {
    const ids = Array.from({ length: 30 }, (_, i) => open({ url: `https://${i}` }));
    s.closeOthers(ids[5]); expect(st().tabs).toHaveLength(1);
    undo(/Closed 30 tabs/);
    expect(st().tabs.slice(1).map((t) => t.id)).toEqual(ids);
  });
  it("never opens two tabs on one saved request", () => {
    s.openSaved(id("a")); const first = st().activeTabId!;
    s.patchRequest(first, { url: "https://draft" }); s.closeTab(first); s.openSaved(id("a")); s.reopenTab();
    const tabs = st().tabs.filter((t) => s.origin(t) === id("a"));
    expect(tabs.map((t) => t.savedId)).toEqual([id("a"), null]);
    expect(tabs[1].request.url).toBe("https://draft");
  });
  it("marks a draft with only notes as unsaved", () => {
    const t = open({ notes: "x" });
    expect(s.isDirty(st().tabs.find((x) => x.id === t)!, [])).toBe(true);
  });
});

describe("saving", () => {
  it("merges changes made during a save and skips unchanged state", async () => {
    let done = () => {};
    api.saveState.mockImplementationOnce(() => new Promise<void>((r) => { done = r; }));
    const t = open({ url: "https://0" }), first = s.flush();
    for (let i = 1; i < 9; i++) { s.patchRequest(t, { url: `https://${i}` }); void s.flush(); }
    done(); expect(await first).toBeNull();
    expect(api.saveState).toHaveBeenCalledTimes(2);
    expect(JSON.stringify(api.saveState.mock.calls[1][0])).toContain("https://8");
    await s.flush(); expect(api.saveState).toHaveBeenCalledTimes(2);
  });
  it("stays open once when saving fails, then quits on the second try", async () => {
    api.saveState.mockRejectedValue("disk full"); open({ url: "https://x" });
    await s.quit(); expect(api.quit).not.toHaveBeenCalled();
    expect(st().notices.at(-1)!.description).toMatch(/disk full.*Quit again/);
    await s.quit(); expect(api.quit).toHaveBeenCalledTimes(1);
  });
  it("warns again after a save has worked", async () => {
    api.saveState.mockRejectedValueOnce("full"); open({ url: "https://x" });
    await s.quit(); await s.flush(); open({ url: "https://y" }); api.saveState.mockRejectedValueOnce("full");
    await s.quit(); expect(api.quit).not.toHaveBeenCalled();
  });
});

describe("sending", () => {
  const extracts = [{ id: "1", enabled: true, source: "body" as const, path: "$.t", variable: "t" }];
  const values = () => st().environments.map((e) => e.variables.map((v) => v.value));
  it("stores extracted values where the request was sent", async () => {
    api.httpSend.mockImplementation(async () => { await wait(5); return response('{"t":"tok"}'); });
    const sent = s.send(open({ url: "https://x", extracts })); s.setActiveEnv(st().environments[1].id); await sent;
    expect(values()).toEqual([["tok"], []]);
  });
  it("skips values with {{ and repairs half surrogates", async () => {
    const t = open({ url: "https://x", extracts });
    api.httpSend.mockResolvedValue(response('{"t":"{{secret}}"}')); await s.send(t);
    expect(values()).toEqual([[], []]); expect(st().runs[t].extracted).toEqual([]);
    expect(st().notices.at(-1)!.title).toMatch(/Not saved.*t/);
    api.httpSend.mockResolvedValue(response('{"t":"\\ud83d and \\ud83d\\ude00"}')); await s.send(t);
    expect(values()[0]).toEqual(["\ufffd and \u{1f600}"]);
  });
  it("shows and records a gRPC reply that arrives after a cancel", async () => {
    api.grpcCall.mockImplementation(async () => { await wait(5); return { code: 1, codeName: "CANCELLED", messages: ["{}"], totalMs: 5 }; });
    const t = open({ url: "x", protocol: "grpc" }), sent = s.send(t); s.cancel(t); await sent;
    expect(st().runs[t]).toMatchObject({ status: "done", grpc: { codeName: "CANCELLED" } });
    expect(st().history).toHaveLength(1);
  });
  it("leaves a cancel without a reply cancelled", async () => {
    api.httpSend.mockImplementation(async () => { await wait(5); throw "Cancelled"; });
    const t = open({ url: "https://x" }), sent = s.send(t); s.cancel(t); await sent;
    expect(st().runs[t].status).toBe("cancelled"); expect(st().history).toHaveLength(0);
  });
  it("does not replace a live WebSocket", async () => {
    api.wsRun.mockImplementation(() => new Promise(() => {}));
    const t = open({ url: "wss://x", protocol: "websocket" }); void s.send(t); const run = st().runs[t].id;
    stream({ id: run, kind: "open", event: "", data: "", at: 1 }); await wait(70); void s.send(t);
    expect(st().runs[t]).toMatchObject({ id: run, status: "streaming" });
  });
  it("never records a negative time", async () => {
    const now = vi.spyOn(Date, "now").mockReturnValueOnce(9e15);
    api.httpSend.mockRejectedValue("no"); await s.send(open({ url: "https://x" })); now.mockRestore();
    expect(st().history[0].elapsedMs).toBe(0);
  });
});

describe("history", () => {
  it("keeps a response without credentials, and opens it with its request", async () => {
    api.httpSend.mockImplementation(async (id: string) => ({ ...response('{"a":1}'), id, url: "https://x/?token=raw", requestHeaders: [["Authorization", "raw"], ["Accept", "a"]] }));
    const t = open({ url: "https://x" }); await s.send(t); await s.keepResponse(t);
    const [id, kept, body] = api.keepResponse.mock.calls[0];
    expect(st().history[0]).toMatchObject({ id, saved: true }); expect(body).toBe(false);
    expect(JSON.stringify(kept)).not.toContain("raw"); expect(kept.http.body).toBe('{"a":1}');
    await s.send(t); s.clearHistory(); expect(st().history.map((h) => h.id)).toEqual([id]);
    api.keptResponse.mockResolvedValue(kept); await s.openHistory(st().history[0]);
    expect(st().runs[st().activeTabId!]).toMatchObject({ id, status: "done", http: { body: '{"a":1}' } });
    s.removeHistory(id); expect(st().history).toEqual([]); undo(/Deleted saved/); expect(st().history[0]).toMatchObject({ id, saved: true });
  });
  it("does not mark a response that could not be written", async () => {
    api.httpSend.mockResolvedValue({ ...response(), url: "https://x", requestHeaders: [] }); api.keepResponse.mockRejectedValue("disk full");
    const t = open({ url: "https://x" }); await s.send(t); await s.keepResponse(t);
    expect(st().history[0].saved).toBeFalsy(); expect(st().notices.at(-1)!.description).toBe("disk full");
  });
  it("drops typed-in credentials but keeps references", async () => {
    api.httpSend.mockResolvedValue(response());
    await s.send(open({ url: "https://x", auth: { ...make.auth("bearer"), token: "raw" }, headers: [make.row("Authorization", "raw"), make.row("X-Api-Key", "{{key}}"), make.row("Accept", "a")] }));
    expect(st().history[0].request.auth.token).toBe("");
    expect(st().history[0].request.headers.map((h) => h.value)).toEqual(["", "{{key}}", "a"]);
    s.openHistory(st().history[0]); expect(st().notices.at(-1)!.title).toMatch(/not kept/);
  });
  it("reopens with the auth the saved request inherits", async () => {
    api.httpSend.mockResolvedValue(response());
    s.openSaved(id("a")); await s.send(st().activeTabId!); s.openHistory(st().history[0]);
    const tab = s.activeTab()!;
    expect(tab.savedId).toBeNull(); expect(s.prepare(tab.request, s.origin(tab)).request.auth.token).toBe("T");
  });
  it("is limited by size as well as count", async () => {
    api.httpSend.mockResolvedValue(response());
    const t = open({ url: "https://x", body: { ...make.body(), mode: "text", text: "x".repeat(2e6) } });
    for (let i = 0; i < 5; i++) await s.send(t);
    expect(st().history).toHaveLength(2);
  });
});

describe("folders", () => {
  it("a clean tab follows the folder, an edited one is left alone and says so", () => {
    s.openSaved(id("a")); const a = st().activeTabId!; s.openSaved(id("b")); const b = st().activeTabId!;
    s.patchRequest(b, { url: "https://mine" });
    const before = st().collections[0], after = { ...before, items: before.items.map((i) => (i.kind === "request" ? { ...i, method: "PUT" } : i)) };
    s.adopt(before, after);
    const tab = (x: string) => st().tabs.find((t) => t.id === x)!;
    expect(tab(a).request.method).toBe("PUT"); expect(s.isDirty(tab(a), st().collections)).toBe(false);
    expect(tab(b).request).toMatchObject({ method: "GET", url: "https://mine" });
    expect(st().notices.map((n) => n.title)).toEqual(["b was changed in the folder"]);
  });
});
describe("a CSV row", () => {
  it("wins over the environment, for that send only", async () => {
    const env = st().activeEnvId!;
    s.patchEnvironment(env, { variables: [make.row("id", "env"), make.row("base", "b")] });
    api.httpSend.mockResolvedValue(response());
    const r = make.request({ url: "https://x/{{id}}" });
    await s.execute(r, null, make.uid(), { id: "7" }); await s.execute(r, null);
    expect(api.httpSend.mock.calls.map((c) => c[2])).toEqual([{ id: "7", base: "b" }, { id: "env", base: "b" }]);
  });
});
