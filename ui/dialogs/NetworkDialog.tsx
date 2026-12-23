import { Add01Icon, Delete02Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/arc/button/button";
import { Icon } from "@/components/arc/lib/icons";
import SegmentedControl from "@/components/arc/segmented-control/segmented-control";
import { Switch } from "@/components/arc/switch/switch";
import { pickFiles } from "@/api";
import { certificate } from "@/lib/make";
import { place, following } from "@/lib/tree";
import { notify, patchNetwork, useStore } from "@/store";
import type { Certificate, Network } from "@/types";
import f from "@/request/fields.module.css";
import s from "./dialogs.module.css";
import { Shell } from "./Shell";

const bundle = (path: string) => /\.(p12|pfx)$/i.test(path);

export function NetworkDialog() {
  const network = useStore((st) => st.network);
  const change = (id: string, patch: Partial<Certificate>) => patchNetwork({ certificates: useStore.getState().network.certificates.map((c) => (c.id === id ? { ...c, ...patch } : c)) });
  const remove = (c: Certificate) => {
    const list = network.certificates, after = following(list, c.id);
    patchNetwork({ certificates: list.filter((x) => x.id !== c.id) });
    notify("Removed certificate", undefined, () => patchNetwork({ certificates: place(useStore.getState().network.certificates, c, after) }));
  };
  const choose = async (id: string, field: "certPath" | "keyPath") => { const [path] = await pickFiles(); if (path) change(id, { [field]: path }); };
  const text = (label: string, value: string, set: (v: string) => void, placeholder = "", secret = false) => (
    <label className={f.field}>{label}<input className={`${f.input} ${f.mono}`} type={secret ? "password" : "text"} value={value} placeholder={placeholder} spellCheck={false} autoCapitalize="off" autoCorrect="off" autoComplete="off" onChange={(e) => set(e.target.value)} /></label>
  );
  const file = (c: Certificate, label: string, field: "certPath" | "keyPath", placeholder: string) => (
    <div className={f.field}><span>{label}</span><div className={f.row}>
      <input className={`${f.input} ${f.mono}`} aria-label={label} value={c[field]} placeholder={placeholder} spellCheck={false} onChange={(e) => change(c.id, { [field]: e.target.value })} />
      <button type="button" className={f.button} onClick={() => void choose(c.id, field)}>Choose file</button>
    </div></div>
  );
  return (
    <Shell title="Proxy and certificates" width={600} tall>
      <div className={s.scroll}>
        <section className={s.section} aria-label="Proxy">
          <h3>Proxy</h3>
          <div className={s.field}><span>Send HTTP requests through</span><SegmentedControl label="Proxy" value={network.proxy} onValueChange={(proxy) => patchNetwork({ proxy: proxy as Network["proxy"] })} options={[{ value: "system", label: "The Mac's proxy" }, { value: "none", label: "None" }, { value: "custom", label: "My own" }]} /></div>
          {network.proxy === "custom" && <div className={f.form} style={{ maxWidth: "none", padding: "4px 0 10px" }}>
            {text("Address", network.proxyUrl, (proxyUrl) => patchNetwork({ proxyUrl }), "http://proxy.example.com:8080")}
            <div className={s.pair}>{text("Username", network.proxyUser, (proxyUser) => patchNetwork({ proxyUser }), "Optional")}{text("Password", network.proxyPassword, (proxyPassword) => patchNetwork({ proxyPassword }), "Optional", true)}</div>
            {text("Connect directly to", network.proxyBypass, (proxyBypass) => patchNetwork({ proxyBypass }), "localhost, *.internal")}
          </div>}
          <p className={s.muted} style={{ paddingBottom: 8 }}>gRPC and WebSocket always connect directly.</p>
        </section>
        <section className={s.section} aria-label="Client certificates">
          <h3>Client certificates</h3>
          <p className={s.muted}>Some servers only let you in with a certificate. Each one is shown to its own host and nowhere else.</p>
          {network.certificates.map((c) => (
            <div key={c.id} className={s.card} role="group" aria-label={`Certificate for ${c.host || "a new host"}`}>
              <header>
                <Switch aria-label="Use this certificate" checked={c.enabled} onCheckedChange={(enabled) => change(c.id, { enabled })} />
                <span className={`${s.grow} ${s.truncate}`}>{c.host || "New certificate"}</span>
                <Button size="sm" variant="ghost" iconOnly aria-label="Remove certificate" onClick={() => remove(c)}><Icon icon={Delete02Icon} size={14} /></Button>
              </header>
              {text("Host", c.host, (host) => change(c.id, { host }), "api.example.com or *.example.com")}
              {file(c, "Certificate", "certPath", ".pem, .crt, .p12 or .pfx")}
              {!bundle(c.certPath) && file(c, "Private key", "keyPath", "Empty if it is in the same file")}
              {text("Passphrase", c.passphrase, (passphrase) => change(c.id, { passphrase }), "Only if the file is protected", true)}
            </div>
          ))}
          <div className={s.field}><Button size="sm" variant="secondary" onClick={() => patchNetwork({ certificates: [...network.certificates, certificate()] })}><Icon icon={Add01Icon} size={14} />Add certificate</Button></div>
        </section>
      </div>
    </Shell>
  );
}
