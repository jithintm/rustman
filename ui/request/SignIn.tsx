import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "@/api";
import { uid } from "@/lib/make";
import { toVars, type ScopedVar } from "@/lib/vars";
import { useStore } from "@/store";
import type { OAuth2, SignedIn } from "@/types";
import f from "./fields.module.css";

/** Mirrors `CALLBACK` in crates/engine/src/oauth.rs. */
export const CALLBACK = "http://localhost:9410/callback";
export const PROVIDERS = [
  // Without access_type Google gives some kinds of app no way to renew the token.
  { id: "google", name: "Google", authUrl: "https://accounts.google.com/o/oauth2/v2/auth?access_type=offline", tokenUrl: "https://oauth2.googleapis.com/token", scope: "openid email" },
  { id: "microsoft", name: "Microsoft", authUrl: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize", tokenUrl: "https://login.microsoftonline.com/common/oauth2/v2.0/token", scope: "openid offline_access" },
  { id: "github", name: "GitHub", authUrl: "https://github.com/login/oauth/authorize", tokenUrl: "https://github.com/login/oauth/access_token", scope: "" },
];
export const providerOf = (o: OAuth2) => PROVIDERS.find((p) => o.authUrl === p.authUrl && o.tokenUrl === p.tokenUrl)?.id ?? "other";

/** Whether someone is signed in with these settings, and the buttons to change that. */
export function SignIn({ oauth, vars, verifyTls }: { oauth: OAuth2; vars: Map<string, ScopedVar>; verifyTls: boolean }) {
  const [state, setState] = useState<SignedIn | null>(null), [waiting, setWaiting] = useState(""), [error, setError] = useState("");
  // Sending can renew a token, or find that the sign-in has ended.
  const sent = useStore((s) => s.history[0]?.id), values = useMemo(() => toVars(vars), [vars]), settings = JSON.stringify(oauth);
  const run = useRef("");
  useEffect(() => {
    let stale = false;
    const timer = setTimeout(() => void api.signedIn(oauth, values).then((s) => { if (!stale) setState(s); }, () => {}), 150);
    return () => { stale = true; clearTimeout(timer); };
  }, [settings, values, sent, waiting]);
  useEffect(() => setError(""), [settings]);
  useEffect(() => () => { if (run.current) void api.cancel(run.current); }, []);

  const signIn = async () => {
    const id = (run.current = uid());
    setError(""); setWaiting(id);
    try { setState(await api.signIn(id, oauth, values, verifyTls)); } catch (e) { if (String(e) !== "Cancelled") setError(String(e)); }
    if (run.current === id) run.current = "";
    setWaiting("");
  };
  const signOut = async () => { await api.signOut(oauth, values).catch((e) => setError(String(e))); setState(null); };
  const until = state?.expires ? new Date(state.expires).toLocaleString([], { dateStyle: "medium", timeStyle: "short" }) : "";
  return (
    <div className={f.status} data-on={!waiting && !!state}>
      <p role="status">{waiting ? "Finish signing in in your browser." : !state ? "Not signed in" : `Signed in${state.renews ? ". Renews by itself." : until ? ` until ${until}` : ""}`}</p>
      <div className={f.spacer} />
      {waiting ? <button type="button" className={f.button} onClick={() => void api.cancel(waiting)}>Cancel</button> : <>
        {state && <button type="button" className={f.button} onClick={() => void signOut()}>Sign out</button>}
        <button type="button" className={`${f.button} ${state ? "" : f.primary}`} onClick={() => void signIn()}>{state ? "Sign in again" : "Sign in"}</button>
      </>}
      {error && <p className={`${f.error} selectable`} role="alert">{error}</p>}
    </div>
  );
}
