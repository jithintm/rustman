import { useState } from "react";
import { ViewIcon, ViewOffSlashIcon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import type { ScopedVar } from "@/lib/vars";
import type { Auth, AuthMode, Grant, OAuth2 } from "@/types";
import { CALLBACK, PROVIDERS, providerOf, SignIn } from "./SignIn";
import { notify } from "@/store";
import f from "./fields.module.css";

export interface AuthFormProps {
  auth: Auth;
  onChange: (auth: Auth) => void;
  /** False on a collection, which has nothing to inherit from. */
  allowInherit: boolean;
  /** Name of the folder or collection that inherited auth comes from. */
  inheritedFrom?: string;
  inheritedAuth?: Auth;
  /** What signing in fills {{names}} with. */
  vars: Map<string, ScopedVar>;
  verifyTls?: boolean;
}

const MODES: [AuthMode, string][] = [["inherit", "Inherit from parent"], ["none", "No auth"], ["bearer", "Bearer token"], ["basic", "Basic"], ["apiKey", "API key"], ["oauth2", "OAuth 2"]];
const label = (mode: AuthMode) => MODES.find((m) => m[0] === mode)![1];

function Field({ name, value, onChange, secret, placeholder, copy }: { copy?: string; name: string; value: string; onChange: (v: string) => void; secret?: boolean; placeholder?: string }) {
  const [show, setShow] = useState(false);
  return (
    <div className={f.field}>
      <span aria-hidden="true">{name}</span>
      <div className={f.row}>
        <input className={`${f.input} ${f.mono}`} aria-label={name} type={secret && !show ? "password" : "text"} value={value} placeholder={placeholder} spellCheck={false} autoCapitalize="off" autoCorrect="off" autoComplete="off" onChange={(e) => onChange(e.target.value)} />
        {copy !== undefined && <button type="button" className={f.button} onClick={() => void navigator.clipboard.writeText(copy).then(() => notify(`Copied ${name.toLowerCase()}`))}>Copy</button>}
        {secret && <button type="button" className={f.icon} aria-label={`Show ${name.toLowerCase()}`} aria-pressed={show} onClick={() => setShow(!show)}><Icon icon={show ? ViewOffSlashIcon : ViewIcon} size={14} /></button>}
      </div>
    </div>
  );
}

export function AuthForm({ auth, onChange, allowInherit, inheritedFrom, inheritedAuth, vars, verifyTls = true }: AuthFormProps) {
  // A loaded collection can still say "inherit", though it has no parent.
  const mode = !allowInherit && auth.mode === "inherit" ? "none" : auth.mode;
  const set = (patch: Partial<Auth>) => onChange({ ...auth, ...patch });
  const oauth = (patch: Partial<OAuth2>) => set({ oauth2: { ...auth.oauth2, ...patch } });
  const signsIn = auth.oauth2.grant === "authorizationCode", found = providerOf(auth.oauth2);
  // Picking Other keeps the addresses, to change them for one company for example.
  const [other, setOther] = useState(false), provider = other ? "other" : found, known = signsIn && provider !== "other";
  return (
    <div className={f.form}>
      <label className={f.field}>Type
        <select className={f.select} value={mode} onChange={(e) => set({ mode: e.target.value as AuthMode })}>
          {MODES.filter((m) => allowInherit || m[0] !== "inherit").map(([value, text]) => <option key={value} value={value}>{text}</option>)}
        </select>
      </label>
      {mode === "inherit" && <p className={f.hint}>{inheritedFrom ? `Inherited from ${inheritedFrom}${inheritedAuth ? `: ${label(inheritedAuth.mode)}` : ""}.` : "No parent sets auth, so none is sent."}</p>}
      {mode === "inherit" && inheritedAuth?.mode === "oauth2" && inheritedAuth.oauth2.grant === "authorizationCode" && <SignIn oauth={inheritedAuth.oauth2} vars={vars} verifyTls={verifyTls} />}
      {mode === "none" && <p className={f.hint}>This request is sent without credentials.</p>}
      {mode === "bearer" && <Field name="Token" secret value={auth.token} placeholder="{{token}}" onChange={(token) => set({ token })} />}
      {mode === "basic" && <>
        <Field name="Username" value={auth.username} onChange={(username) => set({ username })} />
        <Field name="Password" secret value={auth.password} onChange={(password) => set({ password })} />
      </>}
      {mode === "apiKey" && <>
        <Field name="Key name" value={auth.key} placeholder="X-API-Key" onChange={(key) => set({ key })} />
        <Field name="Key value" secret value={auth.value} onChange={(value) => set({ value })} />
        <label className={f.field}>Send in
          <select className={f.select} value={auth.place} onChange={(e) => set({ place: e.target.value as Auth["place"] })}><option value="header">Header</option><option value="query">Query string</option></select>
        </label>
      </>}
      {mode === "oauth2" && <>
        <label className={f.field}>How to get in
          <select className={f.select} value={auth.oauth2.grant} onChange={(e) => oauth({ grant: e.target.value as Grant })}>
            <option value="authorizationCode">Sign in with the browser</option><option value="clientCredentials">Client ID and secret, without a person</option>
          </select>
        </label>
        {signsIn && <>
          <label className={f.field}>Provider
            <select className={f.select} value={provider} onChange={(e) => { const p = PROVIDERS.find((x) => x.id === e.target.value), before = PROVIDERS.find((x) => x.id === found); setOther(!p); if (p) oauth({ authUrl: p.authUrl, tokenUrl: p.tokenUrl, scope: auth.oauth2.scope === (before?.scope ?? "") ? p.scope : auth.oauth2.scope }); }}>
              {PROVIDERS.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}<option value="other">Other</option>
            </select>
          </label>
          {!known && <Field name="Sign-in URL" value={auth.oauth2.authUrl} placeholder="https://auth.example.com/authorize" onChange={(authUrl) => oauth({ authUrl })} />}
        </>}
        {!known && <Field name="Token URL" value={auth.oauth2.tokenUrl} placeholder="https://auth.example.com/oauth/token" onChange={(tokenUrl) => oauth({ tokenUrl })} />}
        <Field name="Client ID" value={auth.oauth2.clientId} onChange={(clientId) => oauth({ clientId })} />
        <Field name="Client secret" secret value={auth.oauth2.clientSecret} placeholder={signsIn ? "Only if your provider gave you one" : undefined} onChange={(clientSecret) => oauth({ clientSecret })} />
        <Field name="Scope" value={auth.oauth2.scope} placeholder="Optional" onChange={(scope) => oauth({ scope })} />
        {signsIn && provider === "microsoft" && !auth.oauth2.scope.includes("offline_access") && <p className={f.hint}>Add offline_access to the scope to stay signed in.</p>}
        {!known && <Field name="Audience" value={auth.oauth2.audience} placeholder="Optional" onChange={(audience) => oauth({ audience })} />}
        {signsIn && <>
          <Field name="Callback address" copy={auth.oauth2.callback || CALLBACK} value={auth.oauth2.callback} placeholder={CALLBACK} onChange={(callback) => oauth({ callback })} />
          <p className={f.hint}>Add this address to your app's settings at the provider. That is where the browser comes back to.</p>
          <SignIn oauth={auth.oauth2} vars={vars} verifyTls={verifyTls} />
        </>}
      </>}
    </div>
  );
}
