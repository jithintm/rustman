import { useMemo } from "react";
import { scopeFor, useStore } from "@/store";

/** Variables visible to a tab, refreshed when a collection or environment changes. */
export function useScope(savedId: string | null) {
  const collections = useStore((s) => s.collections), environments = useStore((s) => s.environments), activeEnvId = useStore((s) => s.activeEnvId);
  return useMemo(() => scopeFor(savedId), [collections, environments, activeEnvId, savedId]);
}
/** The draft as it is now. Read it again after any await, so edits made meanwhile are kept. */
export const draft = (tabId: string) => useStore.getState().tabs.find((t) => t.id === tabId)?.request;
