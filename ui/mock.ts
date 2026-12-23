// Stands in for the Rust side when the UI runs in a plain browser (npm run dev:web). Never used in the app.
import type { AppData, GrpcResponse, HttpResponse, Request, StreamEvent } from "@/types";
import * as make from "./lib/make";
import type { Cookie } from "@/types";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const saved = (over: Partial<Request>) => ({ ...make.request(over), kind: "request" as const });
function sample(): AppData {
  const list = saved({ name: "List orders", url: "{{baseUrl}}/orders", params: [make.row("status", "open"), make.row("limit", "50")] });
  const create = saved({ name: "Create order", method: "POST", url: "{{baseUrl}}/orders", body: { ...make.body(), mode: "json", json: '{\n  "sku": "A-100",\n  "quantity": 2 // comments are fine\n}' }, assertions: [{ id: make.uid(), enabled: true, source: "status", path: "", op: "equals", value: "200" }, { id: make.uid(), enabled: true, source: "body", path: "$.total", op: "greaterThan", value: "500" }] });
  const env = { ...make.environment("Staging"), variables: [make.row("baseUrl", "https://api.example.com"), { ...make.row("token", "s3cret"), secret: true }] };
  return {
    version: 2, activeEnvId: env.id, environments: [env, make.environment("Production")],
    collections: [{ ...make.collection("Orders API"), auth: { ...make.auth("bearer"), token: "{{token}}" }, items: [list, create, { ...make.folder("Admin"), kind: "folder", items: [saved({ name: "Delete order", method: "DELETE", url: "{{baseUrl}}/orders/1" }), saved({ name: "Get inventory", protocol: "grpc", url: "localhost:50051" })] }, saved({ name: "Live updates", protocol: "websocket", url: "wss://echo.example.com" })] }, make.collection("Payments")],
    history: [200, 404, 500, 0].map((status, i) => ({ id: make.uid(), at: Date.now() - i * 4e7, request: make.request({ url: `https://api.example.com/orders/${i}`, method: i % 2 ? "POST" : "GET" }), status, failed: status === 0, elapsedMs: 90 + i })),
    settings: make.settings(), network: make.network(), session: { tabs: [{ id: make.uid(), request: (({ kind: _, ...r }) => r)(create), savedId: create.id, requestTab: "body", responseTab: "body" }], activeTabId: null },
  };
}
const json = '{"id":12345678901234567890,"total":571.20,"currency":"EUR","paid":true,"note":null,"lines":[{"sku":"A-100","quantity":2,"price":285.60}],"links":{}}';
let cookies: Cookie[] = [{ domain: "api.example.com", hostOnly: true, path: "/", name: "session", value: "9f2c1a", secure: true, httpOnly: true, expires: null }, { domain: "example.com", hostOnly: false, path: "/", name: "theme", value: "dark", secure: false, httpOnly: false, expires: Date.now() + 864e5 }];
let signedIn = false, stopWaiting = () => {};
const keptRuns = new Map<string, unknown>();
const emit = (e: StreamEvent) => window.dispatchEvent(new CustomEvent("mock-stream", { detail: e }));

export async function mock(name: string, args: Record<string, any>): Promise<unknown> {
  await wait(30);
  switch (name) {
    case "load_state": if (/locked/.test(location.hash) && !args.withoutSecrets) throw "Yonder could not get the key to your saved passwords and tokens from the Keychain (User interaction is not allowed). Nothing was changed."; return { state: sample(), warning: null };
    case "http_send": {
      await wait(500);
      if (String(args.request.url).includes("fail")) throw "Could not connect to api.example.com: connection refused.";
      const { prettyJson } = await import("./lib/format");
      return { id: args.id, status: 200, statusText: "OK", httpVersion: "HTTP/2", url: args.request.url, headers: [["content-type", "application/json"], ["set-cookie", "a=1"], ["set-cookie", "b=2"]], requestHeaders: [["authorization", "Bearer s3cret"]], body: json, pretty: prettyJson(json), truncated: false, isBinary: false, imageBase64: null, contentType: "application/json", sizeBytes: json.length, ttfbMs: 88, totalMs: 104 } satisfies HttpResponse;
    }
    case "grpc_describe": return [{ name: "shop.Inventory", methods: [{ name: "GetItem", inputType: "shop.GetItemRequest", outputType: "shop.Item", clientStreaming: false, serverStreaming: false, sample: '{\n  "sku": ""\n}' }, { name: "Watch", inputType: "shop.WatchRequest", outputType: "shop.Item", clientStreaming: false, serverStreaming: true, sample: "{}" }] }];
    case "grpc_call": await wait(300); return { id: args.id, code: 0, codeName: "OK", message: "", messages: ['{\n  "sku": "A-100",\n  "stock": "42"\n}'], headers: [], trailers: [["grpc-status", "0"]], totalMs: 31 } satisfies GrpcResponse;
    case "ws_run": for (let i = 0; i < 6; i++) { emit({ id: args.id, kind: i === 0 ? "open" : i % 3 === 1 ? "sent" : "message", event: "", data: i ? `{"tick":${i}}` : "", at: Date.now() }); await wait(200); } return new Promise(() => {});
    case "codegen": return `curl 'https://api.example.com/orders' # ${args.lang}`;
    case "import_text": case "import_file": return { format: "postman", request: null, collections: [make.collection("Imported")], environments: [], warnings: ["Scripts were not imported."] };
    case "save_table": (window as unknown as { saved: unknown }).saved = args; return 0;
    case "set_icon": return null;
    case "list_cookies": return cookies;
    case "clear_cookies": cookies = []; return null;
    case "set_cookie": cookies = [...cookies.filter((c) => c.name !== args.old?.name), args.cookie]; return null;
    case "delete_cookie": cookies = cookies.filter((c) => c.name !== args.cookie.name); return null;
    case "sign_in": await new Promise<void>((done, stop) => { setTimeout(done, 1500); stopWaiting = () => stop("Cancelled"); }); signedIn = true; return { expires: null, renews: true };
    case "cancel": stopWaiting(); return null;
    case "signed_in": return signedIn ? { expires: null, renews: true } : null;
    case "sign_out": signedIn = false; return null;
    case "read_csv": return [["id", "name"], ["1", "Ann"], ["2", "Bo"], ["3", "Cy"]];
    case "folder_start": return { collection: { ...args.collection, folder: `${args.parent}/${args.collection.name}` }, changed: true, notes: [], removed: [] };
    case "folder_open": return { collection: { ...make.collection("Shared API"), folder: args.path }, changed: true, notes: [], removed: [] };
    case "folder_sync": return { collection: args.collection, changed: false, notes: [], removed: [] };
    case "folder_stamps": return args.paths.map(() => "1");
    case "keep_response": keptRuns.set(args.id, args.response); return null;
    case "kept_response": if (!keptRuns.has(args.id)) throw "The saved response could not be read."; return keptRuns.get(args.id);
    case "sheet_app": return "Layers";
    case "replaced": return (window as { __replaced?: string }).__replaced ?? null;
    case "check_update": return { current: "0.2.0", latest: "0.2.0", newer: false, url: "" };
    default: return null;
  }
}
