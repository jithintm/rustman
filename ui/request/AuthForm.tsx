import { useState } from "react";
import { ViewIcon, ViewOffSlashIcon } from "@hugeicons/core-free-icons";
import { Icon } from "@/components/arc/lib/icons";
import type { Auth, AuthMode, OAuth2 } from "@/types";
import f from "./fields.module.css";

export interface AuthFormProps {
  auth: Auth;
  onChange: (auth: Auth) => void;
  /** False on a collection, which has nothing to inherit from. */
  allowInherit: boolean;
  /** Name of the folder or collection that inherited auth comes from. */
  inheritedFrom?: string;
  inheritedMode?: AuthMode;
}

const MODES: [AuthMode, string][] = [["inherit", "Inherit from parent"], ["none", "No auth"], ["bearer", "Bearer token"], ["basic", "Basic"], ["apiKey", "API key"], ["oauth2", "OAuth 2 client credentials"]];
const label = (mode: AuthMode) => MODES.find((m) => m[0] === mode)![1];

function Field({ name, value, onChange, secret, placeholder }: { name: string; value: string; onChange: (v: string) => void; secret?: boolean; placeholder?: string }) {
  const [show, setShow] = useState(false);
  return (
    <div className={f.field}>
      <span aria-hidden="true">{name}</span>
      <div className={f.row}>
        <input className={`${f.input} ${f.mono}`} aria-label={name} type={secret && !show ? "password" : "text"} value={value} placeholder={placeholder} spellCheck={false} autoCapitalize="off" autoCorrect="off" autoComplete="off" onChange={(e) => onChange(e.target.value)} />
        {secret && <button type="button" className={f.icon} aria-label={`Show ${name.toLowerCase()}`} aria-pressed={show} onClick={() => setShow(!show)}><Icon icon={show ? ViewOffSlashIcon : ViewIcon} size={14} /></button>}
      </div>
    </div>
  );
}

export function AuthForm({ auth, onChange, allowInherit, inheritedFrom, inheritedMode }: AuthFormProps) {
  // A loaded collection can still say "inherit", though it has no parent.
  const mode = !allowInherit && auth.mode === "inherit" ? "none" : auth.mode;
  const set = (patch: Partial<Auth>) => onChange({ ...auth, ...patch });
  const oauth = (patch: Partial<OAuth2>) => set({ oauth2: { ...auth.oauth2, ...patch } });
  return (
    <div className={f.form}>
      <label className={f.field}>Type
        <select className={f.select} value={mode} onChange={(e) => set({ mode: e.target.value as AuthMode })}>
          {MODES.filter((m) => allowInherit || m[0] !== "inherit").map(([value, text]) => <option key={value} value={value}>{text}</option>)}
        </select>
      </label>
      {mode === "inherit" && <p className={f.hint}>{inheritedFrom ? `Inherited from ${inheritedFrom}${inheritedMode ? `: ${label(inheritedMode)}` : ""}.` : "No parent sets auth, so none is sent."}</p>}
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
        <Field name="Token URL" value={auth.oauth2.tokenUrl} placeholder="https://auth.example.com/oauth/token" onChange={(tokenUrl) => oauth({ tokenUrl })} />
        <Field name="Client ID" value={auth.oauth2.clientId} onChange={(clientId) => oauth({ clientId })} />
        <Field name="Client secret" secret value={auth.oauth2.clientSecret} onChange={(clientSecret) => oauth({ clientSecret })} />
        <Field name="Scope" value={auth.oauth2.scope} placeholder="Optional" onChange={(scope) => oauth({ scope })} />
        <Field name="Audience" value={auth.oauth2.audience} placeholder="Optional" onChange={(audience) => oauth({ audience })} />
      </>}
    </div>
  );
}
