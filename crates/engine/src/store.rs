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

use crate::model::*;

const FILE: &str = "state.json";
const BACKUP: &str = "state.backup.json";
const HISTORY_CAP: usize = 500;

/// Err means the original could not be read, moved or copied. The app then stays closed to edits, so nothing can overwrite it.
pub fn load(dir: &Path) -> Result<LoadResult, String> {
    let path = dir.join(FILE);
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LoadResult::default()),
        Err(e) => return Err(format!("{} could not be read ({e}).", path.display())),
    };
    match read(&bytes) {
        Ok((state, None)) => Ok(LoadResult { state, warning: None }),
        Ok((state, Some(skipped))) => {
            let original = keep_v1(dir, &bytes).map_err(|e| format!("Your data is from an older version, and a copy could not be kept before converting it ({e})."))?;
            let warning = (!skipped.is_empty()).then(|| format!("Some old entries could not be read: {}. The original is at {}.", skipped.join(", "), original.display()));
            Ok(LoadResult { state, warning })
        }
        Err(why) => set_aside(dir, &why),
    }
}

/// The state, plus what could not be converted when the file is from version 1.
fn read(bytes: &[u8]) -> Result<(State, Option<Vec<String>>), String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| format!("is not valid JSON ({e})"))?;
    match value.get("version") {
        Some(v) if v.as_u64() == Some(2) => serde_json::from_slice(bytes).map(|s| (s, None)).map_err(|e| format!("could not be understood ({e})")),
        Some(v) => Err(format!("has unsupported version {v}")),
        None if ["collections", "history", "environments", "active_env"].iter().any(|k| value.get(k).is_some()) => {
            let (state, skipped) = migrate(&value);
            Ok((state, Some(skipped)))
        }
        None => Err("is not a Yonder data file".into()),
    }
}

pub fn save(dir: &Path, state: &State) -> Result<(), String> {
    let fail = |e: io::Error| format!("Could not save to {}: {e}", dir.display());
    let json = serde_json::to_vec_pretty(&*capped(state)).map_err(|e| e.to_string())?;
    // Never replace a good file with one that load would refuse, such as folders nested too deep.
    serde_json::from_slice::<State>(&json).map_err(|e| format!("Your changes cannot be saved in a readable form ({e})."))?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(fail)?;
    let path = dir.join(FILE);
    match fs::read(&path) {
        Ok(old) => write_atomic(&dir.join(BACKUP), &old).map_err(fail)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(fail(e)),
    }
    write_atomic(&path, &json).map_err(fail)
}

/// Responses the user kept: one file each, so the state file, written after every edit, stays small.
fn kept_path(dir: &Path, id: &str, ext: &str) -> Result<PathBuf, String> {
    let plain = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| dir.join("responses").join(format!("{id}.{ext}"))).ok_or_else(|| "This is not a saved response.".into())
}
pub fn keep_response(dir: &Path, id: &str, response: &Value) -> Result<(), String> {
    let path = kept_path(dir, id, "json")?;
    let fail = |e: io::Error| format!("The response could not be saved ({e}).");
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path.parent().unwrap()).map_err(fail)?;
    write_atomic(&path, &serde_json::to_vec(response).map_err(|e| e.to_string())?).map_err(fail)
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

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", new_id()));
    let result = (|| {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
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

fn set_aside(dir: &Path, why: &str) -> Result<LoadResult, String> {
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
    write_atomic(&kept, &bytes).map_err(|e| format!("{moved}, and the backup could not be copied ({e})."))?;
    Ok(match read(&bytes) {
        Ok((state, _)) => LoadResult { state, warning: Some(format!("{moved}. The previous save was restored, so your last change may be missing.")) },
        Err(_) => LoadResult { state: State::default(), warning: Some(format!("{moved} and Yonder started empty. The backup could not be read either; it is at {}.", kept.display())) },
    })
}

fn keep_v1(dir: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let to = free_name(dir, "state.v1", Some(bytes));
    if !to.exists() {
        write_atomic(&to, bytes)?;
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
