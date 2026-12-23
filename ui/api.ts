import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { AppData, Collection, Cookie, GrpcResponse, GrpcService, HttpResponse, ImportResult, KeptRun, Network, OAuth2, Request, SignedIn, StreamEvent, Synced, UpdateInfo } from "@/types";
import { mock } from "./mock";

export type Vars = Record<string, string>;
export const native = "__TAURI_INTERNALS__" in window;
const call = <T,>(name: string, args: Record<string, unknown> = {}): Promise<T> => (native ? invoke<T>(name, args) : (mock(name, args) as Promise<T>));

/** Every command rejects with a plain sentence that can be shown as is. */
export const api = {
  /** `withoutSecrets` opens the data even though the Keychain does not give the key to its passwords. */
  loadState: (withoutSecrets = false) => call<{ state: AppData; warning: string | null }>("load_state", { withoutSecrets }),
  /** Why passwords are not encrypted on disk, if they are not. */ unprotected: () => call<string | null>("unprotected"),
  setNetwork: (network: Network) => call<void>("set_network", { network }),
  listCookies: () => call<Cookie[]>("list_cookies"),
  setCookie: (old: Cookie | null, cookie: Cookie) => call<void>("set_cookie", { old, cookie }),
  deleteCookie: (cookie: Cookie) => call<void>("delete_cookie", { cookie }),
  /** Opens the browser and waits until the person is back. `cancel` with the same id stops waiting. */
  signIn: (id: string, oauth: OAuth2, vars: Vars, verifyTls: boolean) => call<SignedIn>("sign_in", { id, oauth, vars, verifyTls }),
  signedIn: (oauth: OAuth2, vars: Vars) => call<SignedIn | null>("signed_in", { oauth, vars }),
  signOut: (oauth: OAuth2, vars: Vars) => call<void>("sign_out", { oauth, vars }),
  readCsv: (path: string) => call<string[][]>("read_csv", { path }),
  folderStart: (collection: Collection, parent: string) => call<Synced>("folder_start", { collection, parent }),
  folderOpen: (path: string, collections: Collection[]) => call<Synced>("folder_open", { path, collections }),
  folderSync: (collection: Collection) => call<Synced>("folder_sync", { collection }),
  folderStop: (id: string) => call<void>("folder_stop", { id }),
  folderStamps: (paths: string[]) => call<string[]>("folder_stamps", { paths }),
  showFolder: (path: string) => call<void>("show_folder", { path }),
  saveState: (state: AppData) => call<void>("save_state", { state }),
  httpSend: (id: string, request: Request, vars: Vars) => call<HttpResponse>("http_send", { id, request, vars }),
  grpcDescribe: (request: Request, vars: Vars) => call<GrpcService[]>("grpc_describe", { request, vars }),
  grpcCall: (id: string, request: Request, vars: Vars) => call<GrpcResponse>("grpc_call", { id, request, vars }),
  wsRun: (id: string, request: Request, vars: Vars) => call<void>("ws_run", { id, request, vars }),
  wsSend: (id: string, text: string) => call<void>("ws_send", { id, text }),
  cancel: (id: string) => call<void>("cancel", { id }),
  clearCookies: () => call<void>("clear_cookies"),
  codegen: (request: Request, vars: Vars, lang: string) => call<string>("codegen", { request, vars, lang }),
  importText: (text: string, name?: string) => call<ImportResult>("import_text", { text, name }),
  importFile: (path: string) => call<ImportResult>("import_file", { path }),
  exportCollection: (collection: Collection, path: string) => call<void>("export_collection", { collection, path }),
  saveResponseBody: (id: string, path: string) => call<void>("save_response_body", { id, path }),
  keepResponse: (id: string, response: KeptRun, body: boolean) => call<void>("keep_response", { id, response, body }),
  keptResponse: (id: string) => call<KeptRun>("kept_response", { id }),
  dropResponse: (id: string) => call<void>("drop_response", { id }),
  checkUpdate: () => call<UpdateInfo>("check_update"),
  saveTable: (path: string, data: { sheet?: object; csv?: string }) => call<number>("save_table", { path, sheet: data.sheet ?? null, csv: data.csv ?? null }),
  /** The name of the spreadsheet app of ours that is installed. */ sheetApp: () => call<string | null>("sheet_app"),
  openSaved: (path: string) => call<void>("open_saved", { path }),
  installUpdate: () => call<void>("install_update"),
  replaced: () => call<string | null>("replaced"),
  restart: () => call<void>("restart"),
  setIcon: (icon: string) => call<void>("set_icon", { icon }),
  quit: () => call<void>("quit"),
};
export async function pickFiles(multiple = false, extensions?: string[]): Promise<string[]> {
  if (!native) return ["/tmp/example.txt"];
  const picked = await open({ multiple, filters: extensions && [{ name: "Files", extensions }] });
  return picked === null ? [] : Array.isArray(picked) ? picked : [picked];
}
export async function pickFolder(): Promise<string | null> {
  return native ? open({ directory: true, multiple: false, canCreateDirectories: true }) : "/tmp/apis";
}
export const pickSavePath = async (defaultPath: string) => (native ? save({ defaultPath }) : defaultPath);
export const openLink = (url: string) => (native ? openUrl(url) : Promise.resolve(void window.open(url)));
export const onStream = (fn: (e: StreamEvent) => void) => { if (native) void listen<StreamEvent>("stream", (e) => fn(e.payload)); else window.addEventListener("mock-stream", (e) => fn((e as CustomEvent).detail)); };
export const onMenu = (fn: (id: string) => void) => { if (native) void listen<string>("menu", (e) => fn(e.payload)); };
