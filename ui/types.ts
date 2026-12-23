import type { Look } from "@/theme/theme";
// Mirrors crates/engine/src/model.rs field for field. The comments there define the semantics.
export type Protocol = "http" | "grpc" | "websocket";
export type AuthMode = "inherit" | "none" | "bearer" | "basic" | "apiKey" | "oauth2";
export type BodyMode = "none" | "json" | "text" | "xml" | "form" | "multipart" | "graphql" | "binary";

export interface KeyValue { id: string; key: string; value: string; enabled: boolean; isFile: boolean; secret: boolean }
/** Get a token as the app itself, or let a person sign in with the browser. */
export type Grant = "clientCredentials" | "authorizationCode";
export interface OAuth2 { grant: Grant; authUrl: string; /** Empty means the standard address. */ callback: string; tokenUrl: string; clientId: string; clientSecret: string; scope: string; audience: string }
export interface Auth { mode: AuthMode; token: string; username: string; password: string; key: string; value: string; place: "header" | "query"; oauth2: OAuth2 }
export interface Body { mode: BodyMode; json: string; text: string; xml: string; form: KeyValue[]; multipart: KeyValue[]; graphqlQuery: string; graphqlVariables: string; filePath: string }
export interface Grpc { service: string; method: string; message: string; metadata: KeyValue[]; protoPaths: string[]; tls: boolean }
export interface RequestSettings { timeoutMs: number; followRedirects: boolean; verifyTls: boolean; useCookies: boolean }
export type Source = "status" | "time" | "header" | "body";
export type Op = "equals" | "notEquals" | "contains" | "exists" | "lessThan" | "greaterThan";
export interface Assertion { id: string; enabled: boolean; source: Source; path: string; op: Op; value: string }
export interface Extract { id: string; enabled: boolean; source: Source; path: string; variable: string }
export interface Request {
  id: string; name: string; protocol: Protocol; method: string; url: string; params: KeyValue[]; headers: KeyValue[]; auth: Auth; body: Body;
  grpc: Grpc; settings: RequestSettings; assertions: Assertion[]; extracts: Extract[]; notes: string;
}
export type RequestItem = Request & { kind: "request" };
export interface Folder { id: string; name: string; auth: Auth; items: Item[] }
export type FolderItem = Folder & { kind: "folder" };
export type Item = FolderItem | RequestItem;
export interface Collection { id: string; name: string; auth: Auth; variables: KeyValue[]; items: Item[]; /** Also kept as files here. */ folder: string | null }
export interface Environment { id: string; name: string; variables: KeyValue[] }
export interface HistoryEntry { id: string; at: number; request: Request; status: number; failed: boolean; elapsedMs: number; /** Its response was kept, in a file of its own. */ saved?: boolean }

export interface HttpResponse {
  id: string; status: number; statusText: string; httpVersion: string; url: string; headers: [string, string][]; requestHeaders: [string, string][];
  body: string; pretty: string | null; truncated: boolean; isBinary: boolean; imageBase64: string | null; contentType: string; sizeBytes: number; ttfbMs: number; totalMs: number;
}
export interface GrpcMethod { name: string; inputType: string; outputType: string; clientStreaming: boolean; serverStreaming: boolean; sample: string }
export interface GrpcService { name: string; methods: GrpcMethod[] }
export interface GrpcResponse { id: string; code: number; codeName: string; message: string; messages: string[]; headers: [string, string][]; trailers: [string, string][]; totalMs: number }
export interface StreamEvent { id: string; kind: "open" | "sent" | "message" | "close" | "error"; event: string; data: string; at: number }
export interface ImportResult { format: string; request: Request | null; collections: Collection[]; environments: Environment[]; warnings: string[] }
export interface Certificate { id: string; enabled: boolean; host: string; certPath: string; keyPath: string; passphrase: string }
export interface Network { proxy: "system" | "none" | "custom"; proxyUrl: string; proxyUser: string; proxyPassword: string; proxyBypass: string; certificates: Certificate[] }
export interface Cookie { domain: string; hostOnly: boolean; path: string; name: string; value: string; secure: boolean; httpOnly: boolean; /** Unix milliseconds. */ expires: number | null }
export interface SignedIn { expires: number | null; renews: boolean }
export interface Synced { collection: Collection; changed: boolean; notes: string[]; removed: string[] }
export interface UpdateInfo { current: string; latest: string; newer: boolean; url: string }

export interface Settings {
  theme: "system" | "light" | "dark"; /** Id of the theme in use: a built-in one or one of `looks`. */ look: string; looks: Look[]; layout: "stacked" | "side"; sidebarOpen: boolean; sidebarWidth: number;
  /** Share of the main area given to the request pane, 0.2 to 0.8. */
  split: number; /** Give the pane in use more room. Dragging the divider turns this off. */ follow: boolean; wrap: boolean; checkUpdates: boolean; icon: "night" | "dawn"; /** How JSON bodies are edited. */ bodyView: "form" | "code"; collapsed: Record<string, boolean>;
}
export type RequestTab = "params" | "headers" | "body" | "auth" | "tests" | "settings" | "notes";
export type ResponseTab = "body" | "headers" | "tests" | "changes" | "sent" | "events";
export interface Tab { id: string; request: Request; /** The saved item this tab edits, if any. */ savedId: string | null; /** For a copy of a saved item: where auth and variables are still inherited from. */ from?: string; requestTab: RequestTab; responseTab: ResponseTab }
export interface Session { tabs: Tab[]; activeTabId: string | null; }
export interface AppData { version: number; collections: Collection[]; environments: Environment[]; activeEnvId: string | null; history: HistoryEntry[]; settings: Settings; session: Session; network: Network }

export interface TestResult { id: string; label: string; pass: boolean; detail: string }
export interface Run {
  id: string; status: "sending" | "streaming" | "done" | "error" | "cancelled"; startedAt: number; http: HttpResponse | null; grpc: GrpcResponse | null;
  error: string | null; events: StreamEvent[]; tests: TestResult[]; /** Variables this run copied into the environment. */ extracted: { variable: string; value: string }[];
  /** What history holds about this run. Set once it has finished. */ entry?: HistoryEntry;
}
/** A response kept with its history entry. */
export type KeptRun = Pick<Run, "status" | "startedAt" | "http" | "grpc" | "error" | "events" | "tests">;
export type DialogState =
  | null | { kind: "environments"; id?: string } | { kind: "settings" } | { kind: "themes" } | { kind: "import"; files?: File[] } | { kind: "code" } | { kind: "save"; tabId: string }
  | { kind: "runner"; targetId: string } | { kind: "collection"; id: string; view?: "files" } | { kind: "cookies" } | { kind: "network" }
  | { kind: "confirm"; title: string; message: string; action: string; onConfirm: () => void };
