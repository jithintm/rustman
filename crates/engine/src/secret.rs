//! Passwords, tokens and keys: where they are in the data, and how they are encrypted on disk.
//! One random key lives in the Keychain. Everything secret in our files is encrypted with it.
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
};

use aws_lc_rs::aead::{AES_256_GCM, Aad, Nonce, RandomizedNonceKey};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::Value;

const MARK: &str = "enc:1:";

// ---------- what counts as secret ----------

/// The name of a header, query parameter, field or variable that usually holds a credential.
pub fn is_secret_name(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase().replace('_', "-");
    // Tokens that only say where a list goes on.
    if ["page", "next", "prev", "cursor", "continuation", "sync"].iter().any(|p| n.starts_with(p) && n.contains("token")) {
        return false;
    }
    ["authorization", "cookie", "api-key", "apikey", "token", "secret", "passw", "signature", "credential", "x-auth"].iter().any(|w| n.contains(w)) || n.ends_with("-key")
}

/// False for a value that is only {{references}}, after an optional scheme. Those give nothing away.
fn is_literal(text: &str) -> bool {
    let text = text.trim();
    let rest = match text.split_once(' ') {
        Some((scheme, rest)) if ["bearer", "basic", "token"].contains(&scheme.to_ascii_lowercase().as_str()) => rest,
        _ => text,
    };
    let mut left = rest;
    let mut outside = String::new();
    while let Some(start) = left.find("{{") {
        let Some(end) = left[start..].find("}}") else { break };
        outside.push_str(&left[..start]);
        left = &left[start + end + 2..];
    }
    outside.push_str(left);
    !outside.trim().is_empty()
}

/// The URL without a password before the host or values of key-like parameters. The same text when it has none.
pub fn mask_url(url: &str) -> String {
    let (main, hash) = url.split_once('#').map_or((url, None), |(a, b)| (a, Some(b)));
    let (base, query) = main.split_once('?').map_or((main, None), |(a, b)| (a, Some(b)));
    let mut out = base.to_string();
    // Without a scheme the host comes first.
    if let Some(start) = Some(base.find("//").map_or(0, |i| i + 2)) {
        let end = base[start..].find('/').map_or(base.len(), |i| start + i);
        if let Some(at) = base[start..end].rfind('@')
            && let Some((user, password)) = base[start..start + at].split_once(':')
            && is_literal(password)
        {
            out = format!("{}{user}:{}", &base[..start], &base[start + at..]);
        }
    }
    if let Some(query) = query {
        let pairs: Vec<_> = query.split('&').map(|pair| match pair.split_once('=') {
            Some((name, value)) if (is_secret_name(name) || ["key", "sig"].contains(&name)) && is_literal(value) => format!("{name}="),
            _ => pair.to_string(),
        }).collect();
        out = format!("{out}?{}", pairs.join("&"));
    }
    match hash {
        Some(hash) => format!("{out}#{hash}"),
        None => out,
    }
}

/// The opposite of `mask_url`: puts back the parts that `url` leaves empty and `own` has, whatever else is different.
pub fn unmask_url(url: &str, own: &str) -> String {
    let split = |url: &str| {
        let (main, hash) = url.split_once('#').map_or((url.to_string(), None), |(a, b)| (a.to_string(), Some(b.to_string())));
        let (base, query) = main.split_once('?').map_or((main.clone(), None), |(a, b)| (a.to_string(), Some(b.to_string())));
        (base, query, hash)
    };
    let login = |base: &str| {
        let start = base.find("//").map_or(0, |i| i + 2);
        let end = base[start..].find('/').map_or(base.len(), |i| start + i);
        let at = start + base[start..end].rfind('@')?;
        let (user, password) = base[start..at].split_once(':')?;
        Some((user.to_string(), password.to_string(), at))
    };
    let ((mut base, query, hash), (own_base, own_query, _)) = (split(url), split(own));
    if let (Some((user, password, at)), Some((own_user, own_password, _))) = (login(&base), login(&own_base))
        && password.is_empty() && user == own_user
    {
        base.insert_str(at, &own_password);
    }
    let mut spare: Vec<(String, String)> = own_query.unwrap_or_default().split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let query = query.map(|q| q.split('&').map(|pair| match pair.split_once('=') {
        // In order, so a name that is there twice gets both back.
        Some((name, value)) => match spare.iter().position(|(k, _)| k == name).map(|i| spare.remove(i)) {
            Some((_, old)) if value.is_empty() && mask_url(&format!("?{name}={old}")) != format!("?{name}={old}") => format!("{name}={old}"),
            _ => pair.to_string(),
        },
        None => pair.to_string(),
    }).collect::<Vec<_>>().join("&"));
    base + &query.map(|q| format!("?{q}")).unwrap_or_default() + &hash.map(|h| format!("#{h}")).unwrap_or_default()
}

/// Calls `f` with a stable name and the text of every place that holds, or could hold, a credential.
/// The only list of such places: encryption and collection folders both use it.
pub fn visit(value: &mut Value, f: &mut impl FnMut(&str, Place, &mut String)) {
    walk(value, "", f);
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// The whole text is the secret.
    Whole,
    /// Only parts of a URL are.
    Url,
}
fn walk(value: &mut Value, at: &str, f: &mut impl FnMut(&str, Place, &mut String)) {
    match value {
        Value::Array(list) => {
            let mut seen = std::collections::HashMap::<String, usize>::new();
            for (i, item) in list.iter_mut().enumerate() {
                // Rows are known by name, so one that moved is still found.
                let name = match (&item["key"], &item["id"]) {
                    (Value::String(key), _) => key.trim().to_ascii_lowercase(),
                    (_, Value::String(id)) => id.clone(),
                    _ => i.to_string(),
                };
                let n = seen.entry(name.clone()).or_default();
                *n += 1;
                walk(item, &format!("{at}/{name}#{n}"), f);
            }
        }
        Value::Object(map) => {
            let text = |map: &serde_json::Map<String, Value>, key: &str| map.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            let is_auth = map.contains_key("mode") && map.contains_key("oauth2");
            let is_row = map.contains_key("key") && map.contains_key("enabled") && (map.get("secret") == Some(&Value::Bool(true)) || is_secret_name(&text(map, "key")));
            let is_request = map.contains_key("url") && map.contains_key("method");
            for (key, v) in map.iter_mut() {
                let here = format!("{at}/{key}");
                let place = match key.as_str() {
                    "token" | "password" | "value" if is_auth => Some(Place::Whole),
                    "value" if is_row => Some(Place::Whole),
                    "clientSecret" | "proxyPassword" | "passphrase" => Some(Place::Whole),
                    "url" if is_request => Some(Place::Url),
                    "proxyUrl" | "tokenUrl" | "authUrl" => Some(Place::Url),
                    _ => None,
                };
                match (place, v) {
                    (Some(place), Value::String(text)) => f(&here, place, text),
                    (_, v) => walk(v, &here, f),
                }
            }
        }
        _ => {}
    }
}
/// What may be shared of the text at a place.
pub fn withheld(place: Place, text: &str) -> String {
    match place {
        Place::Whole if is_literal(text) => String::new(),
        Place::Whole => text.into(),
        Place::Url => mask_url(text),
    }
}

// ---------- the key ----------

/// Where the key is kept. Tests have their own, so they never touch the Keychain.
pub trait Keys: Send + Sync {
    /// None means there is no key. An error means it could not be asked for, which is not the same.
    fn read(&self) -> Result<Option<String>, String>;
    /// Never replaces a key.
    fn create(&self, key: &str) -> Result<(), String>;
}

/// Uses Apple's `security` tool. Its items stay readable after an update, while an item made by the app itself
/// belongs to that exact build, and macOS would ask for the password after every update.
pub struct Keychain {
    account: String,
}
impl Keychain {
    /// Each data folder has its own key, so a test copy cannot reach the real one.
    pub fn new(dir: &Path, is_default: bool) -> Self {
        let account = if is_default { "data key".into() } else { format!("data key {}", &hash(&dir.to_string_lossy())[..16]) };
        Self { account }
    }
}
const SERVICE: &str = "Yonder";
impl Keys for Keychain {
    fn read(&self) -> Result<Option<String>, String> {
        if !cfg!(target_os = "macos") {
            return Ok(None);
        }
        let out = Command::new("/usr/bin/security").args(["find-generic-password", "-s", SERVICE, "-a", &self.account, "-w"]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
        match out.status.code() {
            Some(0) => Ok(Some(String::from_utf8_lossy(&out.stdout).trim().to_string())),
            Some(44) => Ok(None),
            _ => Err(String::from_utf8_lossy(&out.stderr).trim().trim_start_matches("security: ").to_string()),
        }
    }
    fn create(&self, key: &str) -> Result<(), String> {
        if !cfg!(target_os = "macos") {
            return Err("This system has no Keychain".into());
        }
        // Through stdin: arguments can be seen by other programs.
        let mut child = Command::new("/usr/bin/security").arg("-i").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let line = format!("add-generic-password -s \"{SERVICE}\" -a \"{}\" -l \"Yonder\" -j \"Encrypts the passwords and tokens saved in Yonder. Without it they cannot be read.\" -w \"{key}\"\n", self.account);
        child.stdin.take().ok_or("No input")?.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        // It reports success even when the command inside failed, so the caller reads the key back.
        match String::from_utf8_lossy(&out.stderr).trim() {
            "" => Ok(()),
            why => Err(why.trim_start_matches("security: ").to_string()),
        }
    }
}

pub fn hash(text: &str) -> String {
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, text.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Encrypts and decrypts with the key, which is read once.
pub struct Vault {
    keys: Box<dyn Keys>,
    state: Mutex<Held>,
}
#[derive(Default)]
struct Held {
    key: Option<RandomizedNonceKey>,
    /// Why nothing is encrypted.
    problem: Option<String>,
}
impl Vault {
    pub fn new(keys: impl Keys + 'static) -> Self {
        Self { keys: Box::new(keys), state: Default::default() }
    }
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn problem(&self) -> Option<String> {
        self.held().problem.clone()
    }
    fn load(held: &mut Held, text: &str) -> Result<(), String> {
        let bytes = BASE64.decode(text).map_err(|_| "The key in the Keychain is damaged".to_string())?;
        held.key = Some(RandomizedNonceKey::new(&AES_256_GCM, &bytes).map_err(|_| "The key in the Keychain is damaged".to_string())?);
        Ok(())
    }
    /// For reading. False when there is no key.
    pub fn unlock(&self) -> Result<bool, String> {
        let mut held = self.held();
        if held.key.is_none() && let Some(text) = self.keys.read()? {
            Self::load(&mut held, &text)?;
        }
        Ok(held.key.is_some())
    }
    /// For writing. Makes a key the first time, and only trusts one the Keychain gives back.
    pub fn ready(&self) -> bool {
        let mut held = self.held();
        if held.key.is_some() {
            return true;
        }
        // Asking again on every save could mean a prompt on every save.
        if held.problem.is_some() {
            return false;
        }
        let made = (|| {
            if let Some(text) = self.keys.read()? {
                return Self::load(&mut held, &text);
            }
            let mut bytes = [0u8; 32];
            aws_lc_rs::rand::fill(&mut bytes).map_err(|_| "No random numbers are available".to_string())?;
            let text = BASE64.encode(bytes);
            self.keys.create(&text)?;
            if self.keys.read()?.as_deref() != Some(&text) {
                return Err("The Keychain did not keep the key".to_string());
            }
            Self::load(&mut held, &text)
        })();
        held.problem = made.err();
        held.problem.is_none()
    }
    pub fn seal(&self, text: &str) -> Result<String, String> {
        let held = self.held();
        let key = held.key.as_ref().ok_or("There is no key to encrypt with.")?;
        let mut bytes = text.as_bytes().to_vec();
        let nonce = key.seal_in_place_append_tag(Aad::empty(), &mut bytes).map_err(|_| "Could not encrypt your passwords and tokens.")?;
        let mut all = nonce.as_ref().to_vec();
        all.extend(bytes);
        Ok(format!("{MARK}{}", BASE64.encode(all)))
    }
    pub fn open(&self, text: &str) -> Option<String> {
        let mut all = BASE64.decode(text.strip_prefix(MARK)?).ok()?;
        let held = self.held();
        let (nonce, bytes) = all.split_at_mut_checked(12)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        String::from_utf8(held.key.as_ref()?.open_in_place(nonce, Aad::empty(), bytes).ok()?.to_vec()).ok()
    }

    /// Encrypts every credential in place.
    pub fn seal_all(&self, value: &mut Value) -> Result<(), String> {
        let mut failed = None;
        visit(value, &mut |_, place, text| {
            if withheld(place, text) != *text {
                match self.seal(text) {
                    Ok(sealed) => *text = sealed,
                    Err(e) => failed = Some(e),
                }
            }
        });
        failed.map_or(Ok(()), Err)
    }
    /// The opposite. What cannot be decrypted is left empty, and counted.
    pub fn open_all(&self, value: &mut Value) -> usize {
        let mut lost = 0;
        visit(value, &mut |_, _, text| {
            if text.starts_with(MARK) {
                *text = self.open(text).unwrap_or_else(|| {
                    lost += 1;
                    String::new()
                });
            }
        });
        lost
    }

    /// A small file that is encrypted as a whole. None when there is none, or it cannot be read.
    pub fn read_file(&self, path: &Path) -> Option<Value> {
        let text = std::fs::read_to_string(path).ok()?;
        self.unlock().ok().filter(|&ok| ok)?;
        serde_json::from_str(&self.open(text.trim())?).ok()
    }
    /// Without a key nothing is written: such a file is never kept in the open.
    pub fn write_file(&self, path: &Path, value: &Value) -> Result<(), String> {
        if !self.ready() {
            return Ok(());
        }
        let sealed = self.seal(&value.to_string())?;
        if let Some(dir) = path.parent() {
            crate::store::private_dir(dir).map_err(|e| e.to_string())?;
        }
        crate::store::write_atomic(path, sealed.as_bytes(), 0o600).map_err(|e| e.to_string())
    }
}
