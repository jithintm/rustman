import type { Collection, Environment, KeyValue } from "@/types";
import { find } from "./tree";

export interface ScopedVar { name: string; value: string; secret: boolean; from: string }
export const BUILT_IN = ["$uuid", "$timestamp", "$isoTimestamp", "$randomInt"];

/** Collection variables first, then the active environment, which wins on a clash. */
export function scope(collections: Collection[], environments: Environment[], activeEnvId: string | null, savedId: string | null): Map<string, ScopedVar> {
  const out = new Map<string, ScopedVar>();
  const add = (rows: KeyValue[], from: string) => { for (const v of rows) if (v.enabled && v.key.trim()) out.set(v.key.trim(), { name: v.key.trim(), value: v.value, secret: v.secret, from }); };
  const hit = savedId ? find(collections, savedId) : null;
  const home = hit?.collection ?? collections.find((c) => c.id === savedId);
  if (home) add(home.variables, home.name);
  const env = environments.find((e) => e.id === activeEnvId);
  if (env) add(env.variables, env.name);
  return out;
}
export const toVars = (s: Map<string, ScopedVar>): Record<string, string> => Object.fromEntries([...s].map(([k, v]) => [k, v.value]));

/** Names used as {{name}} that nothing defines. */
export function missing(text: string, s: Map<string, ScopedVar>): string[] {
  const names = [...text.matchAll(/\{\{([^{}]+)\}\}/g)].map((m) => m[1].trim());
  return [...new Set(names)].filter((n) => !s.has(n) && !BUILT_IN.includes(n));
}
