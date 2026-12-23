import type { Auth, KeyValue, Request } from "@/types";

const REF = /\{\{\s*([^{}]+?)\s*\}\}/g;
const SENSITIVE_HEADER = /^(authorization|proxy-authorization|cookie|x-api-key|api-key|x-auth-token)$/i;

/**
 * Copy of a prepared request and its variables with nothing secret left in them, for code that will be copied around.
 * `secrets` names the variables marked secret.
 */
export function redact(request: Request, vars: Record<string, string>, secrets: Set<string>): { request: Request; vars: Record<string, string> } {
  const hidden = new Set(secrets);
  // Every {{ref}} in a secret field is hidden. A field made only of refs (after an optional scheme) keeps them; anything literal is replaced whole.
  const mask = (value: string, label: string) => {
    if (!value) return value;
    const [, scheme = "", rest] = /^((?:Bearer|Basic|Token)\s+)?([\s\S]*)$/i.exec(value)!;
    for (const m of rest.matchAll(REF)) if (!m[1].startsWith("$")) hidden.add(m[1]);
    return rest.replace(REF, "").trim() ? `${scheme}<${label}>` : value;
  };
  const rows = (list: KeyValue[]) => list.map((r) => (r.secret || SENSITIVE_HEADER.test(r.key.trim()) ? { ...r, value: mask(r.value, r.key.trim().toLowerCase() || "secret") } : r));
  const a = request.auth;
  const auth: Auth = {
    ...a,
    token: a.mode === "bearer" ? mask(a.token, "token") : "",
    password: a.mode === "basic" ? mask(a.password, "password") : "",
    value: a.mode === "apiKey" ? mask(a.value, "api-key") : "",
    oauth2: { ...a.oauth2, clientSecret: a.mode === "oauth2" ? mask(a.oauth2.clientSecret, "client-secret") : "" },
  };
  const safe: Request = {
    ...request, auth,
    url: request.url.replace(/(\/\/[^/?#@:{}]*:)([^/?#@{}]+)@/, "$1<password>@"),
    params: rows(request.params), headers: rows(request.headers),
    body: { ...request.body, form: rows(request.body.form), multipart: rows(request.body.multipart) },
    grpc: { ...request.grpc, metadata: rows(request.grpc.metadata) },
  };
  // A secret value may also have been typed or pasted somewhere as is.
  const literal = [...secrets].map((name) => [vars[name], name] as const).filter(([v]) => v && v.length >= 4).sort((x, y) => y[0].length - x[0].length);
  const scrub = (value: unknown): unknown => {
    if (typeof value === "string") return literal.reduce((text, [secret, name]) => text.split(secret).join(`<${name}>`), value);
    if (Array.isArray(value)) return value.map(scrub);
    return value && typeof value === "object" ? Object.fromEntries(Object.entries(value).map(([k, v]) => [k, scrub(v)])) : value;
  };
  return { request: scrub(safe) as Request, vars: Object.fromEntries(Object.entries(vars).map(([k, v]) => [k, hidden.has(k) ? `<${k}>` : (scrub(v) as string)])) };
}
