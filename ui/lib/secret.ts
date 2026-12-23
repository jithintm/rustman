import type { Auth, HttpResponse, KeyValue, Request } from "@/types";

export const SECRET = /authorization|cookie|api[-_]?key|token|secret|passw|signature|credential|x-auth|[-_]key$/i;
const SECRET_HEADER = /^(proxy-)?authorization$|^cookie$|api-?key|auth-?token|secret/i;

/** Hides userinfo and key-like query values. `isSecret` says which query names to hide. */
export const maskUrl = (url: string, isSecret = (name: string) => SECRET.test(name) || /^(key|sig)$/i.test(name)) =>
  url.replace(/(\/\/)[^/?#@]+@/, "$1••••••••@").replace(/([?&])([^=&#]+)=([^&#]*)/g, (all, sep, name, value) => {
    let plain = name;
    try { plain = decodeURIComponent(name); } catch { /* keep as sent */ }
    return value && isSecret(plain) ? `${sep}${name}=••••••••` : all;
  });

// A {{reference}} gives nothing away, so it stays.
const blank = (value: string) => (value.includes("{{") ? value : "");
const rows = (list: KeyValue[]) => list.map((r) => (SECRET_HEADER.test(r.key.trim()) ? { ...r, value: blank(r.value) } : r));
/** The request without typed-in credentials. History keeps hundreds of copies, which would outlive a changed token. */
export const withoutSecrets = (r: Request): Request => ({
  ...r, headers: rows(r.headers), grpc: { ...r.grpc, metadata: rows(r.grpc.metadata) },
  auth: { ...r.auth, token: blank(r.auth.token), password: blank(r.auth.password), value: blank(r.auth.value), oauth2: { ...r.auth.oauth2, clientSecret: blank(r.auth.oauth2.clientSecret) } },
});
/** A response to keep, without the credentials its request was sent with. `name` is a header or query key that holds one. */
export function keepable(http: HttpResponse, name = ""): HttpResponse {
  const secret = (key: string) => SECRET.test(key) || /^(key|sig)$/i.test(key) || (!!name && key.toLowerCase() === name.toLowerCase());
  return { ...http, url: maskUrl(http.url, secret), requestHeaders: http.requestHeaders.map(([k, v]) => [k, secret(k) ? "(not kept)" : v]) };
}
/** True when the chosen auth, or a credential header, has an empty value. */
export const lacksSecret = ({ auth, headers, grpc }: Request) =>
  ({ bearer: !auth.token, basic: !auth.password, apiKey: !auth.value, oauth2: auth.oauth2.grant === "clientCredentials" && !auth.oauth2.clientSecret } as Partial<Record<Auth["mode"], boolean>>)[auth.mode]
  || [...headers, ...grpc.metadata].some((h) => h.enabled && SECRET_HEADER.test(h.key.trim()) && !h.value);
