import type { Protocol } from "@/types";

const KNOWN: Record<string, string> = { GET: "get", POST: "post", PUT: "put", PATCH: "patch", DELETE: "delete" };
const SHORT: Record<string, string> = { DELETE: "DEL", OPTIONS: "OPT", PATCH: "PAT" };
export const methodColor = (method: string) => `var(--m-${KNOWN[method.toUpperCase()] ?? "other"})`;
/** Fixed-width coloured label used wherever a request is listed. */
export function Method({ request }: { request: { protocol: Protocol; method: string } }) {
  const text = request.protocol === "grpc" ? "RPC" : request.protocol === "websocket" ? "WS" : request.method.toUpperCase();
  return <span className="mono" style={{ flex: "none", width: 34, fontSize: 10, fontWeight: 600, color: request.protocol === "http" ? methodColor(text) : "var(--m-other)" }}>{(SHORT[text] ?? text).slice(0, 4)}</span>;
}
