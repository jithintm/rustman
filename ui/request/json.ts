/** Strings are matched first, so "//" inside a URL is left alone. */
const COMMENTS = /("(?:\\.|[^"\\\n])*")|\/\/[^\n]*|\/\*[\s\S]*?\*\/|(\{\{[^{}\n]*\}\})/g;
const COMMAS = /("(?:\\.|[^"\\\n])*")|,(?=\s*[}\]])/g;

/** Why the text is not JSON, or null. Comments, trailing commas and unquoted {{variables}} are allowed. */
export function jsonProblem(text: string): string | null {
  const bare = text.replace(COMMENTS, (_, string, variable) => string ?? (variable ? "0" : " ")).replace(COMMAS, (_, string) => string ?? "");
  if (!bare.trim()) return null;
  try { JSON.parse(bare); return null; } catch (e) { return (e as Error).message.replace(/^JSON(\.parse| Parse error):\s*/i, ""); }
}
