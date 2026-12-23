import { api, pickSavePath } from "@/api";
import { notify } from "@/store";
import type { HttpResponse } from "@/types";

const EXT: Record<string, string> = {
  "application/json": "json", "text/html": "html", "text/plain": "txt", "text/csv": "csv", "text/css": "css", "application/xml": "xml", "text/xml": "xml",
  "application/javascript": "js", "text/javascript": "js", "application/pdf": "pdf", "application/zip": "zip", "application/gzip": "gz",
  "image/png": "png", "image/jpeg": "jpg", "image/gif": "gif", "image/webp": "webp", "image/svg+xml": "svg", "audio/mpeg": "mp3", "video/mp4": "mp4", "text/event-stream": "txt",
};

export function fileName(res: HttpResponse): string {
  const disposition = res.headers.find(([k]) => k.toLowerCase() === "content-disposition")?.[1] ?? "";
  const extended = /filename\*\s*=\s*[\w-]*'[^']*'([^;]+)/i.exec(disposition)?.[1];
  const quoted = /filename\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^;]+))/i.exec(disposition);
  const decode = (v: string) => { try { return decodeURIComponent(v); } catch { return v; } };
  // The server chooses this name, so it must not be able to choose a directory or a hidden file.
  const clean = (v: string) => v.replace(/[/\\:\x00-\x1f]/g, "_").replace(/^[.\s_]+/, "").trim();
  const given = clean(extended ? decode(extended.trim()) : (quoted?.[1] ?? quoted?.[2] ?? ""));
  if (given) return given;
  const mime = res.contentType.split(";")[0].trim().toLowerCase();
  const ext = EXT[mime] ?? (mime.endsWith("+json") ? "json" : mime.endsWith("+xml") ? "xml" : res.isBinary ? "bin" : "txt");
  let last = "";
  try { last = clean(decode(new URL(res.url).pathname.split("/").filter(Boolean).at(-1) ?? "")); } catch { /* not a URL */ }
  return !last ? `response.${ext}` : /\.[a-z0-9]{1,5}$/i.test(last) ? last : `${last}.${ext}`;
}

export async function saveBody(res: HttpResponse) {
  try {
    const path = await pickSavePath(fileName(res));
    if (!path) return;
    await api.saveResponseBody(res.id, path);
    notify("Saved response body", path);
  } catch (e) { notify("Could not save the body", String(e)); }
}
