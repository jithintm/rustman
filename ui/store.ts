import { create } from "zustand";
import { api, onStream, type Vars } from "./api";
import { readLook } from "./theme/theme";
import { runExtracts, runTests } from "./lib/check";
import * as make from "./lib/make";
import { keepable, lacksSecret, withoutSecrets } from "./lib/secret";
import { lists, newView, type TableView } from "./lib/table";
import * as tree from "./lib/tree";
import { scope, toVars } from "./lib/vars";
import type { AppData, Collection, DialogState, Environment, HistoryEntry, HttpResponse, Item, Network, Request, Run, Session, Settings, StreamEvent, Tab } from "./types";

export interface Notice { title: string; description?: string; undo?: () => void; action?: { label: string; run: () => void } }
/** A response opened as a table. It keeps its own copy of the data, for as long as the app is open. */
export interface Table { id: string; tabId: string; runId: string; name: string; value: unknown; view: TableView }
/** The response others are compared with. */
export interface Baseline { http: HttpResponse; at: number; kept: boolean }
interface Store {
  loaded: boolean; notices: Notice[];
  collections: Collection[]; environments: Environment[]; activeEnvId: string | null; history: HistoryEntry[]; settings: Settings; network: Network;
  /** Why a collection and its folder are out of step, by collection. */ folderProblems: Record<string, string>; /** The Keychain did not open. */ locked: boolean;
  tabs: Tab[]; activeTabId: string | null; closed: Tab[]; runs: Record<string, Run>; dialog: DialogState; palette: boolean;
  tables: Table[]; activeTableId: string | null; /** Per tab, the run whose response was closed. */ hiddenRuns: Record<string, string>; baselines: Record<string, Baseline>;
  /** An update being installed, or waiting for a restart. */ update: { version: string; ready: boolean } | null;
}
export const useStore = create<Store>(() => ({
  loaded: false, notices: [], collections: [], environments: [], activeEnvId: null, history: [], settings: make.settings(), network: make.network(), folderProblems: {}, locked: false,
  tabs: [], activeTabId: null, closed: [], runs: {}, dialog: null, palette: false, tables: [], activeTableId: null, hiddenRuns: {}, baselines: {}, update: null,
}));
const get = useStore.getState, set = useStore.setState;

// ---------- persistence ----------
let timer: ReturnType<typeof setTimeout> | undefined, writing: Promise<string | null> | null = null, written: Store | null = null, warned = false;
const PERSISTED = ["collections", "environments", "activeEnvId", "history", "settings", "network", "tabs", "activeTabId"] as const;
function snapshot(): AppData {
  const s = get();
  return { version: 2, collections: s.collections, environments: s.environments, activeEnvId: s.activeEnvId, history: s.history, settings: s.settings, network: s.network, session: { tabs: s.tabs, activeTabId: s.activeTabId } };
}
/** One save at a time. Changes made during it are saved right after, together. */
async function write(): Promise<string | null> {
  while (PERSISTED.some((k) => get()[k] !== written?.[k])) {
    const now = get();
    try { await api.saveState(snapshot()); written = now; warned = false; } catch (e) { return String(e); }
  }
  return null;
}
/** Resolves to the reason when saving failed. */
export async function flush(): Promise<string | null> {
  clearTimeout(timer); timer = undefined;
  if (!get().loaded) return null;
  const failed = await (writing ??= write().finally(() => { writing = null; }));
  if (failed) notify("Your changes could not be saved", failed);
  return failed;
}
/** Last things to do before leaving, once everything is saved. */
export const leaving: { run: () => Promise<unknown> } = { run: async () => {} };
const leave = () => Promise.race([leaving.run().catch(() => {}), new Promise((r) => setTimeout(r, 3000))]);
/** Saves, then quits. When saving fails the app stays open, and only a second try closes it. */
export async function quit() {
  const failed = await flush();
  if (!failed) await leave();
  if (!failed || warned) return api.quit();
  warned = true;
  notify("Your changes could not be saved", `${failed} Quit again to close without saving.`);
}
/** Restarts into the version already installed. Tabs come back, responses and tables do not. */
export async function restart(sure = false) {
  const busy = Object.values(get().runs).filter((r) => ["sending", "streaming"].includes(r.status)).length;
  if (busy && !sure) return set({ dialog: { kind: "confirm", title: "Restart now?", message: `${busy === 1 ? "A request or connection is" : `${busy} requests or connections are`} still open and will be stopped.`, action: "Restart", onConfirm: () => void restart(true) } });
  if (await flush()) notify("Yonder did not restart", "Your last changes could not be saved.", undefined, { label: "Restart anyway", run: () => void api.restart() });
  else { await leave(); await api.restart(); }
}
function ready(version: string) {
  set({ update: { version, ready: true } });
  // The line about it is in the sidebar, which can be hidden.
  if (!get().settings.sidebarOpen) notify("Update ready", "Restart when it suits you. Your tabs come back.", undefined, { label: "Restart", run: () => void restart() });
}
/** Installs beside the running copy, which keeps working until the next restart. */
export async function installUpdate(version: string) {
  if (get().update) return;
  set({ update: { version, ready: false } });
  try { await api.installUpdate(); ready(version); }
  catch (e) { set({ update: null }); throw e; }
}
/** Also notices an app that something else replaced, such as a build from source. */
export async function findReplaced() {
  const { update } = get();
  if (update) return;
  const version = await api.replaced();
  if (version !== null && !get().update) ready(version);
}
/** A damaged theme must not stop the app from drawing. */
function readSettings(saved: unknown): Settings {
  const all = { ...make.settings(), ...(saved ?? {}) } as Settings;
  return { ...all, looks: (Array.isArray(all.looks) ? all.looks : []).flatMap((l) => readLook(l, String(l?.id ?? make.uid())) ?? []) };
}
let started = false;
export async function load(anyway = false) {
  try {
    const { state, warning } = await api.loadState(anyway);
    const session = (state.session ?? {}) as Partial<Session>;
    const tabs = session.tabs?.length ? session.tabs.map((t) => ({ ...t, request: whole(t.request) })) : [newTab()];
    set({
      collections: state.collections, environments: state.environments, activeEnvId: state.activeEnvId ?? null, history: capped(state.history.map((h) => ({ ...h, request: withoutSecrets(h.request) }))),
      settings: readSettings(state.settings), network: { ...make.network(), ...state.network }, locked: false, tabs, activeTabId: tabs.some((t) => t.id === session.activeTabId) ? session.activeTabId! : tabs[0].id, loaded: true,
      notices: warning ? [{ title: "Your saved data needed attention", description: warning }] : [],
    });
    written = get();
  } catch (e) {
    // Leave `loaded` false so nothing can overwrite a file that could not be read.
    set({ notices: [], locked: /keychain/i.test(String(e)) });
    notify("Yonder could not open your data", String(e));
    return;
  }
  if (started) return;
  started = true;
  useStore.subscribe((now, before) => {
    if (now.network !== before.network) void api.setNetwork(now.network).catch(() => {});
    if (PERSISTED.some((k) => now[k] !== before[k]) && timer === undefined) timer = setTimeout(() => void flush(), 300);
  });
  onStream(onEvent);
  void api.setIcon(get().settings.icon).catch(() => {});
}

// ---------- small helpers ----------
/** An undo stays until it is used or times out. Any other notice only replaces its own kind. */
export const notify = (title: string, description?: string, undo?: () => void, action?: Notice["action"]) => set((s) => ({ notices: [...s.notices.filter((n) => n.undo), { title, description, undo, action }].slice(-4) }));
export const dismiss = (notice: Notice) => set((s) => ({ notices: s.notices.filter((n) => n !== notice) }));
export const setDialog = (dialog: DialogState) => set({ dialog });
export const setPalette = (palette: boolean) => set({ palette });
export const patchSettings = (patch: Partial<Settings>) => set((s) => ({ settings: { ...s.settings, ...patch } }));
export const patchNetwork = (patch: Partial<Network>) => set((s) => ({ network: { ...s.network, ...patch } }));
export const toggleCollapsed = (id: string) => patchSettings({ collapsed: { ...get().settings.collapsed, [id]: !get().settings.collapsed[id] } });
export const useActiveTab = () => useStore((s) => s.tabs.find((t) => t.id === s.activeTabId) ?? null);
export const activeTab = () => get().tabs.find((t) => t.id === get().activeTabId) ?? null;

// ---------- tabs ----------
function newTab(request: Request = make.request(), savedId: string | null = null, from?: string): Tab {
  return { id: make.uid(), request, savedId, from, requestTab: request.body.mode !== "none" ? "body" : "params", responseTab: "body" };
}
/** The item a tab inherits auth and variables from. */
export const origin = (tab: Tab) => tab.savedId ?? tab.from ?? null;
/** Fills in fields that a session written by an older version lacks. */
function whole(r: Request): Request {
  const d = make.request();
  return { ...d, ...r, auth: { ...d.auth, ...r.auth, oauth2: { ...d.auth.oauth2, ...r.auth?.oauth2 } }, body: { ...d.body, ...r.body }, grpc: { ...d.grpc, ...r.grpc }, settings: { ...d.settings, ...r.settings } };
}
export function openTab(request?: Request, savedId: string | null = null, from?: string) {
  const tab = newTab(request, savedId, from);
  set((s) => ({ tabs: [...s.tabs, tab], activeTabId: tab.id }));
}
/** Opens a saved request, or focuses its tab when it is already open. */
export function openSaved(id: string) {
  const open = get().tabs.find((t) => t.savedId === id);
  if (open) return selectTab(open.id);
  const hit = tree.find(get().collections, id);
  if (hit?.item.kind === "request") { const { kind: _, ...request } = hit.item; openTab(structuredClone(request), id); }
}
/** History opens as a new unsaved draft, so it never changes the saved request. */
export async function openHistory(entry: HistoryEntry) {
  const { request } = entry;
  const kept = entry.saved ? await api.keptResponse(entry.id).catch((e) => { notify("The saved response could not be opened", String(e)); return null; }) : null;
  // A draft keeps the id of the item it was opened from.
  const saved = tree.find(get().collections, request.id)?.item, copy = structuredClone(request);
  if (saved?.kind === "request" && saved.auth.mode === copy.auth.mode) copy.auth = structuredClone(saved.auth);
  openTab({ ...copy, id: make.uid() }, null, request.id);
  const tabId = get().activeTabId!;
  if (kept) {
    set((s) => ({ runs: { ...s.runs, [tabId]: { ...kept, id: entry.id, extracted: [], entry } } }));
    if (!kept.http && !kept.grpc) patchTab(tabId, { responseTab: "events" });
  } else if (lacksSecret(copy)) notify("Credentials are not kept in history", "Enter them again before you send this request.");
}
export const duplicateTab = (tab: Tab) => openTab({ ...structuredClone(tab.request), id: make.uid() }, null, origin(tab) ?? undefined);
export const selectTab = (id: string) => set({ activeTabId: id, activeTableId: null });

// ---------- tables ----------
export function openTable(tabId: string, runId: string, value: unknown) {
  const open = get().tables.find((t) => t.tabId === tabId && t.runId === runId);
  if (open) return selectTable(open.id);
  const found = lists(value)[0];
  if (!found) return notify("There is nothing to show as a table", "The response has no list or fields, or it is not complete JSON.");
  const table: Table = { id: make.uid(), tabId, runId, name: found.name, value, view: newView(found.id) };
  set((s) => ({ tables: [...s.tables, table], activeTabId: tabId, activeTableId: table.id }));
}
export const selectTable = (id: string) => set((s) => { const t = s.tables.find((x) => x.id === id); return t ? { activeTabId: t.tabId, activeTableId: id } : {}; });
export const leaveTable = () => set({ activeTableId: null });
export const closeTable = (id: string) => set((s) => ({ tables: s.tables.filter((t) => t.id !== id), activeTableId: s.activeTableId === id ? null : s.activeTableId }));
export const patchTable = (id: string, patch: Partial<Table>) => set((s) => ({ tables: s.tables.map((t) => (t.id !== id ? t : { ...t, ...patch, name: patch.value !== undefined || (patch.view && patch.view.list !== t.view.list) ? lists(patch.value ?? t.value).find((l) => l.id === (patch.view ?? t.view).list)?.name ?? t.name : t.name })) }));
/** Keeps the shown response to compare all later ones with, or goes back to comparing with the previous one. */
export function keepBaseline(tabId: string, kept: boolean) {
  const run = get().runs[tabId];
  if (run?.http) set((s) => ({ baselines: { ...s.baselines, [tabId]: { http: run.http!, at: run.startedAt, kept } } }));
}
export const hideResponse = (tabId: string) => set((s) => (s.runs[tabId] ? { hiddenRuns: { ...s.hiddenRuns, [tabId]: s.runs[tabId].id } } : {}));
export const showResponse = (tabId: string) => set((s) => ({ hiddenRuns: { ...s.hiddenRuns, [tabId]: "" } }));
// Any way of going to another request leaves the table, and a table goes with its request.
useStore.subscribe((now, before) => {
  if (now.tabs !== before.tabs && Object.keys(now.baselines).some((id) => !now.tabs.some((t) => t.id === id))) set({ baselines: Object.fromEntries(Object.entries(now.baselines).filter(([id]) => now.tabs.some((t) => t.id === id))) });
  if (now.tabs !== before.tabs && now.tables.some((t) => !now.tabs.some((x) => x.id === t.tabId))) {
    const tables = now.tables.filter((t) => now.tabs.some((x) => x.id === t.tabId));
    set({ tables, activeTableId: tables.some((t) => t.id === now.activeTableId) ? now.activeTableId : null });
  } else if (now.activeTabId !== before.activeTabId && now.activeTableId && now.activeTableId === before.activeTableId) set({ activeTableId: null });
});

export function stepTab(by: 1 | -1) {
  const { tabs, activeTabId } = get(), at = tabs.findIndex((t) => t.id === activeTabId);
  if (tabs.length) set({ activeTabId: tabs[(at + by + tabs.length) % tabs.length].id });
}
/** Closing never asks: the tabs, drafts included, come back with undo or reopenTab. */
function closeTabs(ids: string[]) {
  const { tabs, activeTabId, collections } = get(), gone = tabs.filter((t) => ids.includes(t.id));
  if (!gone.length) return;
  for (const t of gone) cancel(t.id);
  const left = tabs.filter((t) => !gone.includes(t)), next = left.length ? left : [newTab()], at = tabs.findIndex((t) => t.id === activeTabId);
  const closed = [...get().closed, ...gone];
  set({
    tabs: next, runs: Object.fromEntries(Object.entries(get().runs).filter(([id]) => !ids.includes(id))),
    closed: closed.filter((t, i) => i >= closed.length - Math.max(20, gone.length) || isDirty(t, collections)), // unsaved work is never dropped
    activeTabId: next.some((t) => t.id === activeTabId) ? activeTabId : next[Math.min(at, next.length - 1)].id,
  });
  if (gone.some((t) => isDirty(t, collections))) notify(gone.length === 1 ? "Closed a tab with unsaved changes" : `Closed ${gone.length} tabs, some with unsaved changes`, undefined, () => reopen(gone, tabs));
}
export const closeTab = (id: string) => closeTabs([id]);
export const closeOthers = (id: string) => closeTabs(get().tabs.filter((t) => t.id !== id).map((t) => t.id));
export const closeAllTabs = () => closeTabs(get().tabs.map((t) => t.id));
/** `order` is the tab list from before, to put them back in place. */
function reopen(gone: Tab[], order: Tab[] = []) {
  for (const tab of gone) {
    const { closed, tabs, collections, activeTabId } = get();
    if (!closed.includes(tab)) continue;
    // Two tabs on one saved item would overwrite each other, so the older draft becomes a copy.
    const twin = tab.savedId ? tabs.find((t) => t.savedId === tab.savedId) : undefined, back = twin ? { ...tab, savedId: null, from: tab.savedId! } : tab;
    const keep = !twin || isDirty(tab, collections);
    set({ closed: closed.filter((t) => t !== tab), activeTabId: gone.length > 1 ? activeTabId : keep ? tab.id : twin!.id, tabs: keep ? tree.place(tabs, back, tree.following(order, tab.id)) : tabs });
  }
}
export const reopenTab = () => reopen(get().closed.slice(-1));
export function moveTab(id: string, beforeId: string | null) {
  const tabs = get().tabs, tab = tabs.find((t) => t.id === id);
  if (!tab || id === beforeId) return;
  const rest = tabs.filter((t) => t.id !== id), at = beforeId ? rest.findIndex((t) => t.id === beforeId) : rest.length;
  set({ tabs: [...rest.slice(0, at), tab, ...rest.slice(at)] });
}
export const patchTab = (id: string, patch: Partial<Tab>) => set((s) => ({ tabs: s.tabs.map((t) => (t.id === id ? { ...t, ...patch } : t)) }));
/** The one way to edit a draft. */
export const patchRequest = (tabId: string, patch: Partial<Request>) => set((s) => ({ tabs: s.tabs.map((t) => (t.id === tabId ? { ...t, request: { ...t.request, ...patch } } : t)) }));

const plain = (r: Request) => { const { kind: _, id: __, ...rest } = r as Request & { kind?: string }; return rest; };
const same = (a: unknown, b: unknown): boolean => {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || !a || !b) return false;
  const ka = Object.keys(a), kb = Object.keys(b);
  return ka.length === kb.length && ka.every((k) => same((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
};
/** Takes in what a sync with the collection's folder found. A tab without edits of its own follows. */
export function adopt(before: Collection, after: Collection) {
  const stale: string[] = [];
  set((s) => {
    const collections = s.collections.map((c) => (c.id === after.id ? after : c));
    const tabs = s.tabs.map((t) => {
      const old = t.savedId && tree.find([before], t.savedId)?.item, now = t.savedId && tree.find([after], t.savedId)?.item;
      if (!old || !now || old.kind !== "request" || now.kind !== "request" || same(old, now)) return t;
      if (isDirty(t, [before])) { stale.push(now.name); return t; }
      const { kind: _, ...request } = structuredClone(now);
      return { ...t, request };
    });
    return { collections, tabs };
  });
  for (const name of stale) notify(`${name} was changed in the folder`, "Your open tab has edits of its own. Saving it replaces the newer version.");
}
export function isDirty(tab: Tab, collections: Collection[]): boolean {
  const saved = tab.savedId ? tree.find(collections, tab.savedId)?.item : null;
  if (saved?.kind === "request") return !same(plain(tab.request), plain(saved));
  return !same(plain(tab.request), plain(make.request()));
}

// ---------- saving and the tree ----------
/** Saves over the original. Opens the save dialog when there is none. */
export function saveTab(id: string) {
  const tab = get().tabs.find((t) => t.id === id);
  if (!tab) return;
  if (!tab.savedId || !tree.find(get().collections, tab.savedId)) return setDialog({ kind: "save", tabId: id });
  set((s) => ({ collections: tree.update(s.collections, tab.savedId!, structuredClone(tab.request)) }));
}
export function saveTabAs(id: string, parentId: string, name: string) {
  const tab = get().tabs.find((t) => t.id === id);
  if (!tab) return;
  const request = { ...structuredClone(tab.request), id: make.uid(), name };
  set((s) => ({ collections: tree.insert(s.collections, parentId, { ...request, kind: "request" }), tabs: s.tabs.map((t) => (t.id === id ? { ...t, request, savedId: request.id } : t)) }));
}
/** Renames in the tree and in the open draft, so the tab does not turn dirty. */
export function rename(id: string, name: string) {
  if (!name.trim()) return;
  set((s) => ({
    collections: tree.update(s.collections, id, { name }).map((c) => (c.id === id ? { ...c, name } : c)),
    tabs: s.tabs.map((t) => (t.savedId === id ? { ...t, request: { ...t.request, name } } : t)),
  }));
}
export function addCollection(collection = make.collection()) { set((s) => ({ collections: [...s.collections, collection] })); return collection.id; }
export const patchCollection = (id: string, patch: Partial<Collection>) => set((s) => ({ collections: s.collections.map((c) => (c.id === id ? { ...c, ...patch } : c)) }));
export const patchFolder = (id: string, patch: Partial<Extract<Item, { kind: "folder" }>>) => set((s) => ({ collections: tree.update(s.collections, id, patch) }));
export function addFolder(parentId: string) { const f = make.folder(); set((s) => ({ collections: tree.insert(s.collections, parentId, { ...f, kind: "folder" }) })); return f.id; }
export function addRequest(parentId: string) { const r = make.request(); set((s) => ({ collections: tree.insert(s.collections, parentId, { ...r, kind: "request" }) })); openSaved(r.id); return r.id; }
export const moveItem = (id: string, parentId: string, beforeId?: string) => set((s) => ({ collections: tree.move(s.collections, id, parentId, beforeId) }));
export function duplicate(id: string) {
  const hit = tree.find(get().collections, id);
  if (!hit) return;
  const copy = { ...tree.clone(hit.item), name: `${hit.item.name} copy` } as Item;
  set((s) => ({ collections: tree.insert(s.collections, hit.parents.at(-1)?.id ?? hit.collection.id, copy) }));
}
/** Works for collections, folders and requests. Undo puts back only this item, where it was. */
export function removeAny(id: string) {
  const before = get().collections, collection = before.find((c) => c.id === id), hit = collection ? null : tree.find(before, id);
  if (!collection && !hit) return;
  set({ collections: tree.remove(before, id).filter((c) => c.id !== id) });
  const homes = hit ? [hit.collection, ...hit.parents] : [], after = tree.following(homes.at(-1)?.items ?? before, id);
  notify(`Deleted ${(collection ?? hit!.item).name || "item"}`, collection?.folder ? `Its files in ${collection.folder} stay.` : undefined, () => {
    const now = get().collections;
    if (collection) return set({ collections: tree.place(now, collection, after) });
    // The folder may have been deleted since. The nearest one left takes the item.
    const home = [...homes].reverse().find((h) => now.some((c) => c.id === h.id) || tree.find(now, h.id));
    set({ collections: home ? tree.insert(now, home.id, hit!.item, after) : [...now, { ...make.collection("Restored"), items: [hit!.item] }] });
  });
}

// ---------- environments ----------
export const setActiveEnv = (activeEnvId: string | null) => set({ activeEnvId });
export function addEnvironment(environment = make.environment()) { set((s) => ({ environments: [...s.environments, environment], activeEnvId: s.activeEnvId ?? environment.id })); return environment.id; }
export const patchEnvironment = (id: string, patch: Partial<Environment>) => set((s) => ({ environments: s.environments.map((e) => (e.id === id ? { ...e, ...patch } : e)) }));
export function removeEnvironment(id: string) {
  const { environments, activeEnvId } = get();
  set({ environments: environments.filter((e) => e.id !== id), activeEnvId: activeEnvId === id ? null : activeEnvId });
  const gone = environments.find((e) => e.id === id), after = tree.following(environments, id);
  if (gone) notify("Deleted environment", undefined, () => set((s) => ({ environments: tree.place(s.environments, gone, after), activeEnvId: s.activeEnvId ?? (activeEnvId === id ? id : null) })));
}
/** Writes to the environment that was active when the request was sent. Returns what was stored. */
function storeExtracted(found: { variable: string; value: string }[], envId: string | null) {
  // The next send would expand a {{name}} from a server with the user's own variables.
  const skipped = found.filter((x) => x.value.includes("{{")).map((x) => x.variable);
  if (skipped.length) notify(`Not saved to a variable: ${skipped.join(", ")}`, "The value contains {{, which would be filled in from your other variables.");
  // Half of a surrogate pair cannot be written to disk, and would block every later save.
  const values = found.filter((x) => !x.value.includes("{{")).map((x) => ({ ...x, value: x.value.replace(/[\ud800-\udfff]/gu, "\ufffd") }));
  if (!values.length) return [];
  let env = get().environments.find((e) => e.id === envId);
  if (!env && envId) { notify("Values were not saved", "The environment this request was sent with has been deleted."); return []; }
  if (!env) { env = make.environment("Default"); addEnvironment(env); }
  const variables = [...env.variables];
  for (const { variable, value } of values) {
    const at = variables.findIndex((v) => v.key.trim() === variable);
    if (at >= 0) variables[at] = { ...variables[at], value, enabled: true }; else variables.push(make.row(variable, value));
  }
  patchEnvironment(env.id, { variables });
  return values;
}
/** Keeps or lets go of the response a tab shows. History marks it, and opens it together with its request. */
export async function keepResponse(tabId: string) {
  const run = get().runs[tabId], tab = get().tabs.find((t) => t.id === tabId);
  if (!run?.entry || !tab) return;
  if (get().history.some((h) => h.id === run.id && h.saved)) return unsave(run.id);
  const { status, startedAt, http, grpc, error, events, tests } = run, entry = { ...run.entry, saved: true };
  const auth = tree.effectiveAuth(get().collections, origin(tab), entry.request.auth).auth;
  try { await api.keepResponse(run.id, { status, startedAt, http: http && keepable(http, auth.mode === "apiKey" ? auth.key : ""), grpc, error, events, tests }, !!(http?.truncated || http?.isBinary)); }
  catch (e) { return notify("The response was not saved", String(e)); }
  // Clearing history may have taken the entry away.
  set((s) => ({ history: s.history.some((h) => h.id === entry.id) ? s.history.map((h) => (h.id === entry.id ? { ...h, saved: true } : h)) : [entry, ...s.history].sort((a, b) => b.at - a.at) }));
  notify("Saved response", "Find it in History, marked with a bookmark.");
}
/** The file goes once an undo is no longer offered. One left behind by quitting early does no harm. */
const dropLater = (id: string) => void setTimeout(() => { if (!get().history.some((h) => h.id === id && h.saved)) void api.dropResponse(id).catch(() => {}); }, 15_000);
function unsave(id: string) {
  const mark = (saved: boolean) => set((s) => ({ history: s.history.map((h) => (h.id === id ? { ...h, saved } : h)) }));
  mark(false); dropLater(id);
  notify("Response no longer saved", undefined, () => mark(true));
}
/** Saved responses stay: they were kept on purpose. */
export function clearHistory() {
  const gone = get().history.filter((h) => !h.saved);
  set((s) => ({ history: s.history.filter((h) => h.saved) }));
  notify(get().history.length ? "Cleared history, except saved responses" : "Cleared history", undefined, () => set((s) => ({ history: capped([...s.history, ...gone].sort((a, b) => b.at - a.at)) })));
}
export function removeHistory(id: string) {
  const gone = get().history.find((h) => h.id === id);
  set((s) => ({ history: s.history.filter((h) => h.id !== id) }));
  if (!gone?.saved) return;
  dropLater(id);
  notify("Deleted saved response", undefined, () => set((s) => ({ history: [gone, ...s.history].sort((a, b) => b.at - a.at) })));
}
/** The newest 500, less when their bodies add up: all of it is written on every save. */
const size = ({ body: b, grpc }: Request) => b.json.length + b.text.length + b.xml.length + b.graphqlQuery.length + b.graphqlVariables.length + grpc.message.length;
function capped(history: HistoryEntry[]) {
  let total = 0;
  return history.filter((h, i) => h.saved || (i < 500 && ((total += size(h.request)) <= 5e6 || i === 0)));
}

// ---------- sending ----------
const patchRun = (tabId: string, runId: string, patch: Partial<Run>) => set((s) => (s.runs[tabId]?.id === runId ? { runs: { ...s.runs, [tabId]: { ...s.runs[tabId], ...patch } } } : s));
export const scopeFor = (savedId: string | null) => { const s = get(); return scope(s.collections, s.environments, s.activeEnvId, savedId); };
/** Request with inherited auth filled in, plus its variables. */
export function prepare(request: Request, savedId: string | null, extra: Vars = {}): { request: Request; vars: Vars } {
  return { request: { ...structuredClone(request), auth: tree.effectiveAuth(get().collections, savedId, request.auth).auth }, vars: { ...toVars(scopeFor(savedId)), ...extra } };
}
const fillWith = (vars: Vars) => (text: string) => text.replace(/\{\{([^{}]+)\}\}/g, (all, name: string) => vars[name.trim()] ?? all);
/** The entry has the id of its run, which is how a response finds it again. */
function record(tabId: string, runId: string, request: Request, status: number, elapsedMs: number, failed = false) {
  const entry: HistoryEntry = { id: runId, at: Date.now(), request: withoutSecrets(request), status, failed, elapsedMs };
  set((s) => ({ history: capped([entry, ...s.history]) }));
  patchRun(tabId, runId, { entry });
}
/** Sends one HTTP request outside any tab. The collection runner uses it, with the values of a CSV row as `extra`. */
export async function execute(request: Request, savedId: string | null, runId = make.uid(), extra: Vars = {}): Promise<Pick<Run, "http" | "tests" | "extracted">> {
  const { request: ready, vars } = prepare(request, savedId, extra), envId = get().activeEnvId;
  const http = await api.httpSend(runId, ready, vars);
  const tests = runTests(request.assertions, http, fillWith(vars)), extracted = storeExtracted(runExtracts(request.extracts, http), envId);
  return { http, tests, extracted };
}
export async function send(tabId: string) {
  const tab = get().tabs.find((t) => t.id === tabId);
  if (!tab || !tab.request.url.trim()) return;
  // Sending again must not drop a connection someone is using.
  if (tab.request.protocol === "websocket" && ["sending", "streaming"].includes(get().runs[tabId]?.status)) return;
  cancel(tabId);
  const last = get().runs[tabId];
  if (last?.http && !last.http.isBinary && !get().baselines[tabId]?.kept) set((s) => ({ baselines: { ...s.baselines, [tabId]: { http: last.http!, at: last.startedAt, kept: false } } }));
  // Snapshot now: later edits must not change what history says was sent.
  const request = structuredClone(tab.request), runId = make.uid(), startedAt = Date.now();
  set((s) => ({ runs: { ...s.runs, [tabId]: { id: runId, status: "sending", startedAt, http: null, grpc: null, error: null, events: [], tests: [], extracted: [] } } }));
  // What arrived before a cancel is still shown, so only the run id decides.
  const current = () => get().runs[tabId]?.id === runId, elapsed = () => Math.max(0, Date.now() - startedAt), from = origin(tab);
  try {
    if (request.protocol === "grpc") {
      const { request: ready, vars } = prepare(request, from), grpc = await api.grpcCall(runId, ready, vars);
      if (current()) { patchRun(tabId, runId, { status: "done", grpc }); record(tabId, runId, request, grpc.code, grpc.totalMs); }
    } else if (request.protocol === "websocket") {
      patchTab(tabId, { responseTab: "events" });
      const { request: ready, vars } = prepare(request, from);
      await api.wsRun(runId, ready, vars);
      patchRun(tabId, runId, { status: "done" }); record(tabId, runId, request, 101, elapsed());
    } else {
      const result = await execute(request, from, runId);
      if (!current()) return;
      patchRun(tabId, runId, { ...result, status: "done" }); record(tabId, runId, request, result.http!.status, result.http!.totalMs);
    }
  } catch (e) {
    if (!current() || get().runs[tabId].status === "cancelled") return;
    patchRun(tabId, runId, { status: "error", error: String(e) }); record(tabId, runId, request, 0, elapsed(), true);
  }
}
export function cancel(tabId: string) {
  const run = get().runs[tabId];
  if (!run || (run.status !== "sending" && run.status !== "streaming")) return;
  void api.cancel(run.id);
  // A stream ends on its own and keeps what arrived. Anything else is finished now.
  if (run.status === "sending") patchRun(tabId, run.id, { status: "cancelled" });
}
export const sendMessage = (tabId: string, text: string) => { const run = get().runs[tabId]; return run ? api.wsSend(run.id, text) : Promise.reject("The connection is closed."); };

// Events can arrive thousands a second, so they are applied once per frame.
export const MAX_EVENTS = 5000;
let queue: StreamEvent[] = [], frame: ReturnType<typeof setTimeout> | undefined;
function onEvent(event: StreamEvent) {
  queue.push(event);
  frame ??= setTimeout(drain, 50);
}
function drain() {
  const events = queue; queue = []; frame = undefined;
  for (const [tabId, run] of Object.entries(get().runs)) {
    const mine = events.filter((e) => e.id === run.id);
    if (!mine.length) continue;
    const live = run.status === "sending" || run.status === "streaming";
    patchRun(tabId, run.id, { events: [...run.events, ...mine].slice(-MAX_EVENTS), status: live ? "streaming" : run.status });
    if (run.status === "sending") patchTab(tabId, { responseTab: "events" });
  }
}
