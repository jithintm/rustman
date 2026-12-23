import type { HttpResponse } from "@/types";

const parsed = new WeakMap<HttpResponse, { value: unknown } | null>();
type RawJson = { rawJSON?: (text: string) => unknown };

/** Parsed once per response. Numbers a double cannot hold keep their original text where the engine allows it. */
export function parse(res: HttpResponse) {
  if (!parsed.has(res)) {
    const raw = (JSON as RawJson).rawJSON;
    const keep = (_: string, v: unknown, context?: { source?: string }) => (raw && typeof v === "number" && context?.source && String(v) !== context.source ? raw(context.source) : v);
    try { parsed.set(res, { value: JSON.parse(res.body, keep) }); } catch { parsed.set(res, null); }
  }
  return parsed.get(res);
}
