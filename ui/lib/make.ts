import type { Auth, Body, Certificate, Collection, Environment, Folder, Grpc, KeyValue, Network, Request, Settings } from "@/types";

export const uid = () => crypto.randomUUID();
export const row = (key = "", value = ""): KeyValue => ({ id: uid(), key, value, enabled: true, isFile: false, secret: false });
export const auth = (mode: Auth["mode"] = "inherit"): Auth => ({ mode, token: "", username: "", password: "", key: "", value: "", place: "header", oauth2: { grant: "clientCredentials", authUrl: "", callback: "", tokenUrl: "", clientId: "", clientSecret: "", scope: "", audience: "" } });
export const body = (): Body => ({ mode: "none", json: "", text: "", xml: "", form: [], multipart: [], graphqlQuery: "", graphqlVariables: "", filePath: "" });
export const grpc = (): Grpc => ({ service: "", method: "", message: "", metadata: [], protoPaths: [], tls: false });
export const request = (over: Partial<Request> = {}): Request => ({
  id: uid(), name: "New request", protocol: "http", method: "GET", url: "", params: [], headers: [], auth: auth(), body: body(), grpc: grpc(),
  settings: { timeoutMs: 30000, followRedirects: true, verifyTls: true, useCookies: true }, assertions: [], extracts: [], notes: "", ...over,
});
export const folder = (name = "New folder"): Folder => ({ id: uid(), name, auth: auth(), items: [] });
export const collection = (name = "New collection"): Collection => ({ id: uid(), name, auth: auth("none"), variables: [], items: [], folder: null });
export const environment = (name = "New environment"): Environment => ({ id: uid(), name, variables: [] });
export const network = (): Network => ({ proxy: "system", proxyUrl: "", proxyUser: "", proxyPassword: "", proxyBypass: "localhost, 127.0.0.1, ::1", certificates: [] });
export const certificate = (): Certificate => ({ id: uid(), enabled: true, host: "", certPath: "", keyPath: "", passphrase: "" });
export const settings = (): Settings => ({ theme: "system", look: "iris", looks: [], layout: "side", sidebarOpen: true, sidebarWidth: 264, split: 0.5, follow: true, wrap: true, checkUpdates: true, icon: "night", bodyView: "form", collapsed: {} });
