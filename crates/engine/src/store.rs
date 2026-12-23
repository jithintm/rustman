//! `<dir>/state.json`: atomic private saves, v1 migration, and damaged files are set aside, never deleted.
use std::{
    borrow::Cow,
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;
use serde_json::Value;

use crate::{model::*, secret::Vault};

const FILE: &str = "state.json";
const BACKUP: &str = "state.backup.json";
const HISTORY_CAP: usize = 500;

/// Version 2 with its credentials encrypted. The key check tells a wrong key from a damaged value.
const SEALED: u64 = 3;
const CHECK: &str = "keyCheck";
const NO_KEY: &str = "Yonder could not get the key to your saved passwords and tokens from the Keychain";

enum Unread {
    Damaged(String),
    /// The Keychain did not answer. Trying again may work.
    Locked(String),
}

/// Err means the original could not be read, moved or copied. The app then stays closed to edits, so nothing can overwrite it.
/// `without_secrets` opens data whose key cannot be had, after keeping a copy.
pub fn load(dir: &Path, vault: &Vault, without_secrets: bool) -> Result<LoadResult, String> {
    let path = dir.join(FILE);
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LoadResult::default()),
        Err(e) => return Err(format!("{} could not be read ({e}).", path.display())),
    };
    match read(&bytes, vault, without_secrets) {
        Ok(Opened { state, skipped: None, lost: 0 }) => Ok(LoadResult { state, warning: None }),
        Ok(Opened { state, skipped: None, .. }) => {
            // Saving replaces what cannot be read now. The copy keeps it, in case the key comes back.
            let kept = free_name(dir, "state.locked", Some(&bytes));
            let open = serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())?;
            // Written without them at once, so later saves work whether or not there is a key by then.
            write_atomic(&kept, &bytes, 0o600).and_then(|()| write_atomic(&path, &open, 0o600)).map_err(|e| format!("{NO_KEY}, and your data could not be copied first ({e})."))?;
            Ok(LoadResult { state, warning: Some(format!("The key to your saved passwords and tokens is not in the Keychain, so they are empty now. Type them in again. The encrypted original is at {}.", kept.display())) })
        }
        Ok(Opened { state, skipped: Some(skipped), .. }) => {
            let original = keep_v1(dir, &bytes).map_err(|e| format!("Your data is from an older version, and a copy could not be kept before converting it ({e})."))?;
            let warning = (!skipped.is_empty()).then(|| format!("Some old entries could not be read: {}. The original is at {}.", skipped.join(", "), original.display()));
            Ok(LoadResult { state, warning })
        }
        Err(Unread::Locked(why)) => Err(format!("{NO_KEY} ({why}). Nothing was changed.")),
        Err(Unread::Damaged(why)) => set_aside(dir, &why, vault),
    }
}

struct Opened {
    state: State,
    /// What could not be converted, when the file is from version 1.
    skipped: Option<Vec<String>>,
    /// Credentials that could not be decrypted.
    lost: usize,
}
fn read(bytes: &[u8], vault: &Vault, without_secrets: bool) -> Result<Opened, Unread> {
    let damaged = |why: String| Unread::Damaged(why);
    let mut value: Value = serde_json::from_slice(bytes).map_err(|e| damaged(format!("is not valid JSON ({e})")))?;
    let state = |value: Value| serde_json::from_value::<State>(value).map_err(|e| damaged(format!("could not be understood ({e})")));
    match value.get("version") {
        Some(v) if v.as_u64() == Some(2) => Ok(Opened { state: state(value)?, skipped: None, lost: 0 }),
        Some(v) if v.as_u64() == Some(SEALED) => {
            let found = match vault.unlock() {
                Ok(found) => found,
                Err(_) if without_secrets => false,
                Err(e) => return Err(Unread::Locked(e)),
            };
            let right = found && value[CHECK].as_str().is_some_and(|c| vault.open(c).is_some());
            let lost = vault.open_all(&mut value);
            value["version"] = 2.into();
            Ok(Opened { state: state(value)?, skipped: None, lost: if right { lost } else { lost.max(1) } })
        }
        Some(v) => Err(damaged(format!("has unsupported version {v}"))),
        None if ["collections", "history", "environments", "active_env"].iter().any(|k| value.get(k).is_some()) => {
            let (state, skipped) = migrate(&value);
            Ok(Opened { state, skipped: Some(skipped), lost: 0 })
        }
        None => Err(damaged("is not a Yonder data file".into())),
    }
}

fn sealed(mut value: Value, vault: &Vault) -> Result<Vec<u8>, String> {
    vault.seal_all(&mut value)?;
    value["version"] = SEALED.into();
    value[CHECK] = vault.seal("yonder")?.into();
    serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())
}
fn is_sealed(bytes: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Head {
        version: Option<u64>,
    }
    serde_json::from_slice::<Head>(bytes).is_ok_and(|h| h.version == Some(SEALED))
}

/// Without a key, credentials are written as they were before: readable, in a file only this account can open.
pub fn save(dir: &Path, state: &State, vault: &Vault) -> Result<(), String> {
    let fail = |e: io::Error| format!("Could not save to {}: {e}", dir.display());
    let plain = serde_json::to_vec_pretty(&*capped(state)).map_err(|e| e.to_string())?;
    // Never replace a good file with one that load would refuse, such as folders nested too deep.
    let value: Value = serde_json::from_slice(&plain).map_err(|e| format!("Your changes cannot be saved in a readable form ({e})."))?;
    serde_json::from_slice::<State>(&plain).map_err(|e| format!("Your changes cannot be saved in a readable form ({e})."))?;
    private_dir(dir).map_err(fail)?;
    let path = dir.join(FILE);
    let old = match fs::read(&path) {
        Ok(old) => Some(old),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(fail(e)),
    };
    let encrypt = vault.ready();
    if !encrypt && old.as_deref().is_some_and(is_sealed) {
        return Err(format!("{NO_KEY}. Saving now would store them unprotected, so nothing was saved."));
    }
    let json = if encrypt { sealed(value, vault)? } else { plain };
    if let Some(old) = old {
        // The backup of a file from before encryption must not keep the credentials readable.
        let old = match serde_json::from_slice::<Value>(&old) {
            Ok(value) if encrypt && value["version"].as_u64() == Some(2) => sealed(value, vault)?,
            _ => old,
        };
        write_atomic(&dir.join(BACKUP), &old, 0o600).map_err(fail)?;
    }
    write_atomic(&path, &json, 0o600).map_err(fail)
}

/// Responses the user kept: one file each, so the state file, written after every edit, stays small.
fn kept_path(dir: &Path, id: &str, ext: &str) -> Result<PathBuf, String> {
    let plain = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| dir.join("responses").join(format!("{id}.{ext}"))).ok_or_else(|| "This is not a saved response.".into())
}
pub fn keep_response(dir: &Path, id: &str, response: &Value) -> Result<(), String> {
    let path = kept_path(dir, id, "json")?;
    let fail = |e: io::Error| format!("The response could not be saved ({e}).");
    private_dir(path.parent().unwrap()).map_err(fail)?;
    write_atomic(&path, &serde_json::to_vec(response).map_err(|e| e.to_string())?, 0o600).map_err(fail)
}
pub fn kept_response(dir: &Path, id: &str) -> Result<Value, String> {
    let bytes = fs::read(kept_path(dir, id, "json")?).map_err(|e| format!("The saved response could not be read ({e})."))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("The saved response is damaged ({e})."))
}
/// Where the complete body goes, when the UI only has a part of it.
pub fn kept_body(dir: &Path, id: &str) -> Result<PathBuf, String> {
    kept_path(dir, id, "body")
}
pub fn drop_response(dir: &Path, id: &str) -> Result<(), String> {
    for ext in ["json", "body"] {
        match fs::remove_file(kept_path(dir, id, ext)?) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(format!("The saved response could not be deleted ({e}).")),
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn private_dir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}
pub(crate) fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", new_id()));
    let result = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    } else if let Some(dir) = path.parent() {
        // Makes the rename durable; not all filesystems allow it.
        let _ = fs::File::open(dir).and_then(|d| d.sync_all());
    }
    result
}

/// History is newest first. Keeps the newest by time without reordering; among equal times
/// (migrated data records none) the earlier position counts as newer.
fn capped(state: &State) -> Cow<'_, State> {
    let h = &state.history;
    if h.len() <= HISTORY_CAP {
        return Cow::Borrowed(state);
    }
    let mut keep: Vec<usize> = (0..h.len()).collect();
    keep.sort_by_key(|&i| (!h[i].saved, std::cmp::Reverse(h[i].at)));
    keep.truncate(HISTORY_CAP.max(h.iter().filter(|e| e.saved).count()));
    keep.sort_unstable();
    let mut out = state.clone();
    out.history = keep.into_iter().map(|i| h[i].clone()).collect();
    Cow::Owned(out)
}

fn free_name(dir: &Path, stem: &str, same: Option<&[u8]>) -> PathBuf {
    let mut path = dir.join(format!("{stem}.json"));
    let mut n = 1;
    while path.exists() && !same.is_some_and(|b| fs::read(&path).is_ok_and(|old| old == b)) {
        path = dir.join(format!("{stem}-{n}.json"));
        n += 1;
    }
    path
}

fn set_aside(dir: &Path, why: &str, vault: &Vault) -> Result<LoadResult, String> {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let from = dir.join(FILE);
    let to = free_name(dir, &format!("state.damaged-{secs}"), None);
    fs::rename(&from, &to).map_err(|e| format!("{} {why}, and it could not be moved aside ({e}).", from.display()))?;
    let _ = fs::set_permissions(&to, std::os::unix::fs::PermissionsExt::from_mode(0o600));
    let moved = format!("Your data file {why}. It was moved to {}", to.display());
    let backup = dir.join(BACKUP);
    let Ok(bytes) = fs::read(&backup) else {
        return Ok(LoadResult { state: State::default(), warning: Some(format!("{moved} and Yonder started empty.")) });
    };
    // Saving replaces the backup, so it is kept under its own name, readable or not.
    let kept = free_name(dir, &format!("state.kept-{secs}"), Some(&bytes));
    write_atomic(&kept, &bytes, 0o600).map_err(|e| format!("{moved}, and the backup could not be copied ({e})."))?;
    Ok(match read(&bytes, vault, true) {
        Ok(Opened { state, .. }) => LoadResult { state, warning: Some(format!("{moved}. The previous save was restored, so your last change may be missing.")) },
        Err(_) => LoadResult { state: State::default(), warning: Some(format!("{moved} and Yonder started empty. The backup could not be read either; it is at {}.", kept.display())) },
    })
}

fn keep_v1(dir: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let to = free_name(dir, "state.v1", Some(bytes));
    if !to.exists() {
        write_atomic(&to, bytes, 0o600)?;
    }
    Ok(to)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OldRow {
    key: String,
    value: String,
    enabled: bool,
}

#[derive(Deserialize)]
enum OldAuth {
    None,
    Bearer(String),
    Basic { username: String, password: String },
    ApiKey { key: String, value: String, in_header: bool },
}

#[derive(Deserialize)]
enum OldBody {
    None,
    RawJson(String),
    RawText(String),
    FormUrlEncoded(Vec<OldRow>),
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OldGrpc {
    host: String,
    service: String,
    method: String,
    message: String,
    metadata: Vec<OldRow>,
}

#[derive(Deserialize)]
struct OldRequest {
    name: String,
    method: String,
    url: String,
    #[serde(default)]
    params: Vec<OldRow>,
    #[serde(default)]
    headers: Vec<OldRow>,
    #[serde(default)]
    auth: Option<OldAuth>,
    #[serde(default)]
    body: Option<OldBody>,
    #[serde(default)]
    protocol: String,
    #[serde(default)]
    grpc: OldGrpc,
}

fn rows(old: Vec<OldRow>) -> Vec<KeyValue> {
    old.into_iter()
        .filter(|r| !r.key.is_empty() || !r.value.is_empty())
        .map(|r| KeyValue { enabled: r.enabled, ..KeyValue::new(r.key, r.value) })
        .collect()
}

fn request(old: OldRequest) -> Request {
    let mut r = Request { name: old.name, method: old.method.to_uppercase(), url: old.url, params: rows(old.params), headers: rows(old.headers), ..Request::default() };
    let a = &mut r.auth;
    a.mode = AuthMode::None;
    match old.auth {
        Some(OldAuth::Bearer(token)) => (a.mode, a.token) = (AuthMode::Bearer, token),
        Some(OldAuth::Basic { username, password }) => (a.mode, a.username, a.password) = (AuthMode::Basic, username, password),
        Some(OldAuth::ApiKey { key, value, in_header }) => {
            (a.mode, a.key, a.value) = (AuthMode::ApiKey, key, value);
            a.place = if in_header { KeyPlace::Header } else { KeyPlace::Query };
        }
        _ => {}
    }
    let b = &mut r.body;
    match old.body {
        Some(OldBody::RawJson(t)) => (b.mode, b.json) = (BodyMode::Json, t),
        Some(OldBody::RawText(t)) => (b.mode, b.text) = (BodyMode::Text, t),
        Some(OldBody::FormUrlEncoded(f)) => (b.mode, b.form) = (BodyMode::Form, rows(f)),
        _ => {}
    }
    let g = old.grpc;
    r.grpc = Grpc { service: g.service, method: g.method, message: g.message, metadata: rows(g.metadata), ..Grpc::default() };
    if old.protocol == "Grpc" {
        r.protocol = Protocol::Grpc;
        if !g.host.is_empty() {
            r.grpc.tls = g.host.starts_with("https://");
            let previous = std::mem::replace(&mut r.url, g.host);
            if !previous.is_empty() && previous != r.url {
                r.notes = format!("Previous URL: {previous}");
            }
        }
    } else if !g.host.is_empty() {
        r.notes = format!("gRPC host: {}", g.host);
    }
    r
}

/// Each entry is read on its own, so one bad one only loses itself.
fn migrate(v: &Value) -> (State, Vec<String>) {
    fn list<'a>(v: &'a Value, key: &str, skipped: &mut Vec<String>) -> &'a [Value] {
        match v.get(key) {
            Some(Value::Array(a)) => a,
            None | Some(Value::Null) => &[],
            Some(_) => {
                skipped.push(format!("\"{key}\""));
                &[]
            }
        }
    }
    fn name(v: &Value) -> String {
        v["name"].as_str().unwrap_or_default().to_string()
    }
    fn parse(v: &Value, what: &str, skipped: &mut Vec<String>) -> Option<Request> {
        match OldRequest::deserialize(v) {
            Ok(old) => Some(request(old)),
            Err(_) => {
                skipped.push(format!("{what} \"{}\"", name(v)));
                None
            }
        }
    }
    fn items(v: &Value, skipped: &mut Vec<String>) -> Vec<Item> {
        let mut out = vec![];
        for f in list(v, "folders", skipped) {
            if f.is_object() {
                out.push(Item::Folder(Folder { name: name(f), items: items(f, skipped), ..Folder::default() }));
            } else {
                skipped.push("a folder".into());
            }
        }
        for r in list(v, "requests", skipped) {
            out.extend(parse(r, "request", skipped).map(Item::Request));
        }
        out
    }

    let mut state = State::default();
    let mut skipped = vec![];
    for c in list(v, "collections", &mut skipped) {
        if c.is_object() {
            state.collections.push(Collection { name: name(c), items: items(c, &mut skipped), ..Collection::default() });
        } else {
            skipped.push("a collection".into());
        }
    }
    let active = v["active_env"].as_u64().unwrap_or(0) as usize;
    let environments = list(v, "environments", &mut skipped);
    let active = if active < environments.len() { active } else { 0 };
    for (i, e) in environments.iter().enumerate() {
        let Some(vars) = e["vars"].as_object() else {
            skipped.push(format!("environment \"{}\"", name(e)));
            continue;
        };
        // v1 always created this empty one so that something could be selected.
        if vars.is_empty() && name(e) == "No Environment" {
            continue;
        }
        let mut variables = vec![];
        for (k, value) in vars {
            match value.as_str() {
                Some(s) => variables.push(KeyValue::new(k, s)),
                None => skipped.push(format!("variable \"{k}\"")),
            }
        }
        variables.sort_by(|a, b| a.key.cmp(&b.key));
        let env = Environment { name: name(e), variables, ..Environment::default() };
        if i == active {
            state.active_env_id = Some(env.id.clone());
        }
        state.environments.push(env);
    }
    // v1 appended, v2 lists the newest first.
    for h in list(v, "history", &mut skipped).iter().rev() {
        let Some(request) = parse(&h["request"], "history entry", &mut skipped) else { continue };
        state.history.push(HistoryEntry {
            id: new_id(),
            at: 0,
            request,
            status: h["status"].as_u64().and_then(|s| s.try_into().ok()).unwrap_or(0),
            failed: false,
            elapsed_ms: h["elapsed_ms"].as_u64().unwrap_or(0),
            saved: false,
        });
    }
    (state, skipped)
}
