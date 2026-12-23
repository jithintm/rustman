import { useState } from "react";
import { Switch } from "@/components/arc/switch/switch";
import { patchRequest } from "@/store";
import type { RequestSettings, Tab } from "@/types";
import f from "./fields.module.css";

export function SettingsTab({ tab }: { tab: Tab }) {
  const { settings, protocol } = tab.request;
  const set = (patch: Partial<RequestSettings>) => patchRequest(tab.id, { settings: { ...settings, ...patch } });
  // Holds what is typed, so an emptied field does not mean "no limit".
  const [timeout, setTimeoutText] = useState<string | null>(null);
  const toggles: (readonly [keyof Omit<RequestSettings, "timeoutMs">, string])[] = [...(protocol === "http" ? [["followRedirects", "Follow redirects"] as const] : []), ["verifyTls", "Verify TLS certificates"], ...(protocol === "grpc" ? [] : [["useCookies", "Send and store cookies"] as const])];
  return (
    <div className={f.form}>
      <label className={f.field}>Timeout in milliseconds
        <input className={f.input} inputMode="numeric" value={timeout ?? settings.timeoutMs} onChange={(e) => { const text = e.target.value.replace(/\D/g, "").slice(0, 9); setTimeoutText(text); if (text) set({ timeoutMs: Number(text) }); }} onBlur={() => setTimeoutText(null)} />
        <span className={f.hint}>0 waits without a limit.</span>
      </label>
      {toggles.map(([key, text]) => <Switch key={key} label={text} checked={settings[key]} onCheckedChange={(on) => set({ [key]: on })} />)}
    </div>
  );
}
