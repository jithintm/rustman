export const bytes = (n: number) => (n < 1000 ? `${n} B` : n < 1e6 ? `${(n / 1e3).toFixed(1)} kB` : `${(n / 1e6).toFixed(1)} MB`);
export const duration = (ms: number) => (ms < 1000 ? `${Math.round(ms)} ms` : ms < 60000 ? `${(ms / 1000).toFixed(2)} s` : `${Math.floor(ms / 60000)} min ${Math.round((ms % 60000) / 1000)} s`);
export const statusTone = (s: number): "neutral" | "success" | "info" | "warning" | "danger" => (s >= 500 || s === 0 ? "danger" : s >= 400 ? "warning" : s >= 300 ? "info" : s >= 200 ? "success" : "neutral");
/** Name shown for a request, falling back to its URL. */
export const title = (r: { name: string; url: string }) => (r.name && r.name !== "New request" ? r.name : r.url.replace(/^\w+:\/\//, "") || "New request");
export function ago(at: number): string {
  if (!at) return "Earlier";
  const d = new Date(at), today = new Date(); today.setHours(0, 0, 0, 0);
  if (at >= today.getTime()) return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return d.toLocaleDateString([], { day: "numeric", month: "short" });
}
/** Re-indents JSON text without parsing numbers, so key order and big integers survive. Null when invalid. */
export function prettyJson(text: string): string | null {
  try { JSON.parse(text); } catch { return null; }
  let out = "", depth = 0;
  const nl = () => `\n${"  ".repeat(depth)}`;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '"') { const start = i; for (i++; text[i] !== '"'; i++) if (text[i] === "\\") i++; out += text.slice(start, i + 1); }
    else if (c === "{" || c === "[") {
      let end = i + 1;
      while (/\s/.test(text[end])) end++;
      if (text[end] === "}" || text[end] === "]") { out += c + text[end]; i = end; } else { depth++; out += c + nl(); }
    } else if (c === "}" || c === "]") { depth--; out += nl() + c; }
    else if (c === ",") out += c + nl();
    else if (c === ":") out += ": ";
    else if (!/\s/.test(c)) out += c;
  }
  return out;
}
