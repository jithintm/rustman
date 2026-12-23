//! A collection as plain files in a folder, one per request, so it can be kept in Git and shared.
//!
//! The app keeps its own full copy. `sync` compares three versions of every item: ours, the file, and what both were
//! last time. One side changed: the other takes it. Both changed: both are kept. A folder or file that cannot be read
//! is left alone and never counts as deleted. Credentials stay in the app.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{model::*, secret::{self, Vault}, store};

const ROOT: &str = "yonder.yaml";
const FOLDER: &str = "folder.yaml";
const MAX_FILES: usize = 5000;
const MAX_DEPTH: usize = 20;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Synced {
    pub collection: Collection,
    /// The collection differs from the one that was passed in.
    pub changed: bool,
    /// Things to tell the user, one sentence each.
    pub notes: Vec<String>,
    /// Names of items whose files are gone.
    pub removed: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Collection,
    Folder,
    Request,
}
#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    parent: String,
    /// The whole item except its children.
    value: Value,
    /// What is compared and written: no credentials, no defaults, no row ids.
    tidy: Value,
    children: Vec<String>,
}
impl Node {
    fn new(kind: Kind, parent: &str, value: Value, children: Vec<String>) -> Self {
        let tidy = tidy(kind, &value);
        Self { kind, parent: parent.into(), value, tidy, children }
    }
    fn name(&self) -> &str {
        self.value["name"].as_str().unwrap_or_default()
    }
    fn hash(&self) -> String {
        secret::hash(&format!("{} {}", self.parent, self.tidy))
    }
}
type Nodes = BTreeMap<String, Node>;

struct OnDisk {
    node: Node,
    path: PathBuf,
    raw: String,
    /// As written in the file.
    order: Vec<String>,
}

/// What both sides were after the last sync.
#[derive(Default, Serialize, Deserialize)]
struct Base {
    nodes: HashMap<String, BaseNode>,
}
#[derive(Clone, Serialize, Deserialize)]
struct BaseNode {
    hash: String,
    path: PathBuf,
    children: Vec<String>,
}

// ---------- items and text ----------

fn defaults(kind: Kind) -> Value {
    match kind {
        Kind::Collection => json!(Collection { name: String::new(), ..Default::default() }),
        Kind::Folder => json!(Folder { name: String::new(), ..Default::default() }),
        Kind::Request => json!(Request { name: String::new(), ..Default::default() }),
    }
}
fn tidy(kind: Kind, value: &Value) -> Value {
    let mut out = strip(value, &defaults(kind));
    if let Value::Object(map) = &mut out {
        for gone in ["id", "kind", "items", "folder"] {
            map.remove(gone);
        }
        // Always there: a file with an address is how a request is told from other YAML files.
        let always: &[&str] = if kind == Kind::Request { &["name", "method", "url"] } else { &["name"] };
        let mut all = Map::new();
        for key in always {
            all.insert((*key).into(), value[*key].clone());
        }
        for (k, v) in std::mem::take(map) {
            all.entry(k).or_insert(v);
        }
        *map = all;
    }
    out
}
/// Leaves out what is the same as the default, which `serde(default)` fills in again.
fn strip(value: &Value, default: &Value) -> Value {
    let Value::Object(map) = value else { return value.clone() };
    let mut out = Map::new();
    for (key, v) in map {
        let v = match v {
            Value::Array(rows) => {
                let row = match key.as_str() {
                    "assertions" => json!(Assertion::default()),
                    "extracts" => json!(Extract::default()),
                    "params" | "headers" | "form" | "multipart" | "metadata" | "variables" => json!(KeyValue::default()),
                    _ => Value::Null,
                };
                rows.iter().map(|r| {
                    let mut r = strip(r, &row);
                    if let Value::Object(r) = &mut r {
                        r.remove("id");
                    }
                    r
                }).collect()
            }
            Value::Object(_) => strip(v, &default[key]),
            _ => v.clone(),
        };
        let empty = v.as_object().is_some_and(|m| m.is_empty());
        if !empty && v != default[key] {
            out.insert(key.clone(), v);
        }
    }
    Value::Object(out)
}
fn shared(value: &Value) -> Value {
    let mut out = value.clone();
    secret::visit(&mut out, &mut |_, place, text| *text = secret::withheld(place, text));
    out
}
type Secrets = HashMap<String, String>;
/// The credentials of one item, by where they are in it.
fn secrets_of(value: &Value) -> Secrets {
    let mut known = Secrets::new();
    secret::visit(&mut value.clone(), &mut |at, place, text| {
        if secret::withheld(place, text) != *text {
            known.insert(at.to_string(), text.clone());
        }
    });
    known
}
/// Puts back the credentials the file leaves out.
fn with_secrets(mut value: Value, known: &Secrets) -> Value {
    secret::visit(&mut value, &mut |at, place, text| {
        match (known.get(at), place) {
            (Some(own), secret::Place::Url) => *text = secret::unmask_url(text, own),
            (Some(own), _) if text.is_empty() => *text = own.clone(),
            _ => {}
        }
    });
    value
}

/// By hand, because serde_json's exact numbers mean nothing to another format.
fn to_yaml(v: &Value) -> serde_yaml_ng::Value {
    use serde_yaml_ng::Value as Y;
    match v {
        Value::Null => Y::Null,
        Value::Bool(b) => Y::Bool(*b),
        Value::Number(n) => n.as_u64().map(|n| Y::Number(n.into())).or(n.as_i64().map(|n| Y::Number(n.into()))).unwrap_or_else(|| Y::Number(n.as_f64().unwrap_or_default().into())),
        Value::String(s) => Y::String(s.clone()),
        Value::Array(a) => Y::Sequence(a.iter().map(to_yaml).collect()),
        Value::Object(m) => Y::Mapping(m.iter().map(|(k, v)| (Y::String(k.clone()), to_yaml(v))).collect()),
    }
}
/// `text` says whether an unquoted 5, true or date in this place is meant as text, as it is everywhere but in a few fields.
fn from_yaml(v: serde_yaml_ng::Value, key: &str) -> Value {
    use serde_yaml_ng::Value as Y;
    let typed = ["enabled", "secret", "isFile", "tls", "timeoutMs", "followRedirects", "verifyTls", "useCookies", "yonder"].contains(&key);
    match v {
        Y::Bool(b) if typed => Value::Bool(b),
        Y::Number(n) if typed => n.as_u64().map(Value::from).unwrap_or(Value::Null),
        Y::Bool(b) => Value::String(b.to_string()),
        Y::Number(n) => Value::String(n.to_string()),
        Y::Null => Value::Null,
        Y::String(s) => Value::String(s),
        Y::Sequence(a) => a.into_iter().map(|v| from_yaml(v, key)).collect(),
        Y::Mapping(m) => Value::Object(m.into_iter().filter_map(|(k, v)| Some((k.as_str()?.to_string(), v))).filter(|(_, v)| !v.is_null()).map(|(k, v)| { let v = from_yaml(v, &k); (k, v) }).collect()),
        Y::Tagged(t) => from_yaml(t.value, key),
    }
}
fn text_of(id: &str, node: &Node, order: &[String]) -> Result<String, String> {
    let mut map = Map::new();
    if node.kind == Kind::Collection {
        map.insert("yonder".into(), 1.into());
    }
    if let Value::Object(tidy) = &node.tidy {
        map.extend(tidy.clone());
    }
    if !order.is_empty() {
        map.insert("order".into(), json!(order));
    }
    map.insert("id".into(), id.into());
    serde_yaml_ng::to_string(&to_yaml(&Value::Object(map))).map_err(|e| e.to_string())
}

// ---------- the collection as a flat list, and back ----------

fn flatten(c: &Collection) -> Nodes {
    fn ids(items: &[Item]) -> Vec<String> {
        items.iter().map(|i| match i { Item::Folder(f) => f.id.clone(), Item::Request(r) => r.id.clone() }).collect()
    }
    fn walk(items: &[Item], parent: &str, out: &mut Nodes) {
        for item in items {
            match item {
                Item::Folder(f) => {
                    out.insert(f.id.clone(), Node::new(Kind::Folder, parent, json!(Folder { items: vec![], ..f.clone() }), ids(&f.items)));
                    walk(&f.items, &f.id, out);
                }
                Item::Request(r) => {
                    out.insert(r.id.clone(), Node::new(Kind::Request, parent, json!(r), vec![]));
                }
            }
        }
    }
    let mut out = Nodes::new();
    out.insert(c.id.clone(), Node::new(Kind::Collection, "", json!(Collection { items: vec![], ..c.clone() }), ids(&c.items)));
    walk(&c.items, &c.id, &mut out);
    out
}
fn build(nodes: &Nodes, root: &str) -> Result<Collection, String> {
    fn items(nodes: &Nodes, ids: &[String]) -> Result<Vec<Item>, serde_json::Error> {
        ids.iter().filter_map(|id| nodes.get(id)).map(|n| Ok(match n.kind {
            Kind::Request => Item::Request(serde_json::from_value(n.value.clone())?),
            _ => Item::Folder(Folder { items: items(nodes, &n.children)?, ..serde_json::from_value(n.value.clone())? }),
        })).collect()
    }
    let node = &nodes[root];
    let make = || Ok::<_, serde_json::Error>(Collection { items: items(nodes, &node.children)?, ..serde_json::from_value(node.value.clone())? });
    make().map_err(|e| e.to_string())
}

// ---------- reading the folder ----------

struct Scan {
    found: BTreeMap<String, OnDisk>,
    /// Known files that are there but cannot be read, by id.
    unreadable: HashMap<String, PathBuf>,
    /// Every name in every folder we looked at, so nothing of anyone else's is overwritten.
    taken: HashSet<PathBuf>,
}
fn lower(path: &Path) -> PathBuf {
    path.to_string_lossy().to_lowercase().into()
}
fn list(dir: &Path) -> io::Result<Vec<(String, PathBuf, bool)>> {
    let mut all = vec![];
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let (name, kind) = (entry.file_name().to_string_lossy().into_owned(), entry.file_type()?);
        // Links could lead out of the folder, or in circles.
        if !name.starts_with('.') && name != "node_modules" && !kind.is_symlink() {
            all.push((name, entry.path(), kind.is_dir()));
        }
    }
    all.sort();
    Ok(all)
}
fn parse(raw: &str) -> Option<Value> {
    serde_yaml_ng::from_str(raw).ok().map(|v| from_yaml(v, "")).filter(Value::is_object)
}
/// Fills in the defaults. None when a field has the wrong type.
fn whole(kind: Kind, mut value: Value, id: &str) -> Option<Value> {
    value["id"] = id.into();
    Some(match kind {
        Kind::Collection => json!(serde_json::from_value::<Collection>(value).ok()?),
        Kind::Folder => json!(serde_json::from_value::<Folder>(value).ok()?),
        Kind::Request => json!(serde_json::from_value::<Request>(value).ok()?),
    })
}

struct Reader<'a> {
    base: &'a Base,
    by_path: HashMap<PathBuf, String>,
    root: PathBuf,
    scan: Scan,
    count: usize,
}
impl Reader<'_> {
    /// The id in the file, unless another file has it already: then this one is a copy.
    fn id(&self, value: &Value, path: &Path) -> String {
        let own = value["id"].as_str().filter(|id| !id.trim().is_empty()).unwrap_or_default().to_string();
        let taken = self.scan.found.contains_key(&own) || self.scan.unreadable.contains_key(&own);
        // The copy may come first in the alphabet. The original is where it was last time.
        let elsewhere = self.base.nodes.get(&own).is_some_and(|b| lower(&b.path) != lower(path) && self.root.join(&b.path).exists());
        if own.is_empty() || taken || elsewhere { new_id() } else { own }
    }
    fn read(&mut self, path: &Path) -> Result<(PathBuf, Option<(String, Value)>), String> {
        self.count += 1;
        if self.count > MAX_FILES {
            return Err(format!("This folder has more than {MAX_FILES} files. Choose one that only holds the collection."));
        }
        let relative = path.strip_prefix(&self.root).unwrap_or(path).to_path_buf();
        let text = fs::read(path).ok().and_then(|b| String::from_utf8(b).ok());
        Ok((relative, text.and_then(|raw| parse(&raw).map(|v| (raw, v)))))
    }
    fn dir(&mut self, dir: &Path, parent: &str, depth: usize) -> Result<Vec<(String, String)>, String> {
        let entries = list(dir).map_err(|e| format!("{} could not be read ({e}).", dir.display()))?;
        let mut children = vec![];
        for (name, path, is_dir) in entries {
            let relative = path.strip_prefix(&self.root).unwrap_or(&path).to_path_buf();
            self.scan.taken.insert(lower(&relative));
            if is_dir && depth < MAX_DEPTH {
                if let Some(id) = self.folder(&path, &name, parent, depth)? {
                    children.push((name, id));
                }
            } else if let Some(stem) = name.strip_suffix(".yaml").filter(|_| !is_dir && name != ROOT && name != FOLDER) {
                let (relative, read) = self.read(&path)?;
                let good = read.filter(|(_, v)| v["url"].is_string()).and_then(|(raw, v)| {
                    let id = self.id(&v, &relative);
                    Some((raw, whole(Kind::Request, v, &id)?, id))
                });
                if let Some((raw, mut value, id)) = good {
                    if value["name"].as_str().is_none_or(|n| n.is_empty() || n == "New request" && !raw.contains("New request")) {
                        value["name"] = stem.into();
                    }
                    self.scan.found.insert(id.clone(), OnDisk { node: Node::new(Kind::Request, parent, value, vec![]), path: relative, raw, order: vec![] });
                    children.push((stem.into(), id));
                } else if let Some(id) = self.by_path.get(&lower(&relative)).cloned() {
                    // It keeps its place in the list.
                    children.push((stem.into(), id.clone()));
                    self.scan.unreadable.insert(id, relative);
                }
            }
        }
        Ok(children)
    }
    fn folder(&mut self, dir: &Path, name: &str, parent: &str, depth: usize) -> Result<Option<String>, String> {
        let path = dir.join(FOLDER);
        // Another collection inside this one looks after itself.
        if dir.join(ROOT).exists() {
            return Ok(None);
        }
        let exists = path.exists();
        let relative = path.strip_prefix(&self.root).unwrap_or(&path).to_path_buf();
        let (raw, value) = if exists { self.read(&path)?.1.unwrap_or_default() } else { (String::new(), json!({ "name": name })) };
        let id = self.id(&value, &relative);
        let whole = whole(Kind::Folder, value.clone(), &id).filter(|_| value.is_object());
        let known = self.by_path.get(&lower(&relative)).cloned();
        if let (None, Some(id)) = (&whole, known) {
            self.scan.unreadable.insert(id.clone(), relative);
            self.dir(dir, &id, depth + 1)?;
            return Ok(Some(id));
        }
        let mut value = whole.unwrap_or_else(|| json!(Folder { id: id.clone(), name: name.into(), ..Default::default() }));
        if value["name"].as_str().is_none_or(str::is_empty) {
            value["name"] = name.into();
        }
        // Reserved first, so a copy of this folder inside it gets a new id.
        self.scan.found.insert(id.clone(), OnDisk { node: Node::new(Kind::Folder, parent, value.clone(), vec![]), path: relative, raw, order: names(&value, "order") });
        let children = self.dir(dir, &id, depth + 1)?;
        if children.is_empty() && !exists {
            self.scan.found.remove(&id);
            return Ok(None);
        }
        self.arrange(&id, children);
        Ok(Some(id))
    }
    /// Listed ones first, in that order. The rest by name.
    fn arrange(&mut self, id: &str, children: Vec<(String, String)>) {
        let Some(at) = self.scan.found.get_mut(id) else { return };
        at.order = parse(&at.raw).map(|v| names(&v, "order")).unwrap_or_default();
        let place = |name: &str| at.order.iter().position(|o| o == name).unwrap_or(usize::MAX);
        let mut children = children;
        children.sort_by_key(|(name, _)| place(name));
        at.node.children = children.into_iter().map(|(_, id)| id).collect();
    }
}
fn names(value: &Value, key: &str) -> Vec<String> {
    value[key].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn missing(root: &Path) -> String {
    format!("The folder {} is not there, or has no {ROOT}. Yonder keeps its own copy and will not touch the folder until it is back.", root.display())
}
fn scan(root: &Path, base: &Base) -> Result<(String, Scan), String> {
    let raw = fs::read_to_string(root.join(ROOT)).map_err(|_| missing(root))?;
    let value = parse(&raw).ok_or_else(|| format!("{ROOT} in {} cannot be read. If Git left conflict marks in it, fix those first. Nothing was changed.", root.display()))?;
    if value["yonder"].as_u64() != Some(1) {
        return Err(format!("{ROOT} in {} was made by a newer version of Yonder, or is not a collection. Nothing was changed.", root.display()));
    }
    let id = value["id"].as_str().filter(|id| !id.is_empty()).map(String::from).unwrap_or_else(new_id);
    let whole = whole(Kind::Collection, value, &id).ok_or_else(|| format!("{ROOT} in {} has a value of the wrong kind. Nothing was changed.", root.display()))?;
    let by_path = base.nodes.iter().map(|(id, b)| (lower(&b.path), id.clone())).collect();
    let mut reader = Reader { base, by_path, root: root.into(), count: 0, scan: Scan { found: BTreeMap::new(), unreadable: HashMap::new(), taken: HashSet::new() } };
    reader.scan.found.insert(id.clone(), OnDisk { node: Node::new(Kind::Collection, "", whole, vec![]), path: ROOT.into(), raw, order: vec![] });
    let children = reader.dir(root, &id, 0)?;
    reader.arrange(&id, children);
    Ok((id, reader.scan))
}

/// Changes when any file is added, removed or written. Cheap enough to ask every few seconds.
pub fn stamp(root: &Path) -> String {
    fn walk(dir: &Path, depth: usize, left: &mut usize, out: &mut String) {
        for (name, path, is_dir) in list(dir).unwrap_or_default() {
            if is_dir && depth < MAX_DEPTH && *left > 0 {
                walk(&path, depth + 1, left, out);
            } else if name.ends_with(".yaml") && *left > 0 && let Ok(m) = fs::metadata(&path) {
                *left -= 1;
                out.push_str(&format!("{} {} {}.{}\n", path.display(), m.len(), m.mtime(), m.mtime_nsec()));
            }
        }
    }
    let mut out = String::new();
    walk(root, 0, &mut { MAX_FILES }, &mut out);
    secret::hash(&out)
}

// ---------- both ways ----------

fn base_path(data: &Path, id: &str) -> PathBuf {
    data.join("folders").join(format!("{}.json", &secret::hash(id)[..32]))
}

/// Brings the collection and its folder in line, and returns the collection as it is now.
pub fn sync(data: &Path, vault: &Vault, collection: &Collection) -> Result<Synced, String> {
    let root = PathBuf::from(collection.folder.as_deref().ok_or("This collection has no folder.")?);
    let base: Base = fs::read(base_path(data, &collection.id)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let (root_id, disk) = scan(&root, &base)?;
    if root_id != collection.id {
        return Err(format!("The folder {} now holds a different collection. Nothing was changed.", root.display()));
    }
    let mine = flatten(collection);
    merge((data, vault), &root, collection, mine, base, disk, false)
}

/// `join`: a collection we have meets a folder it was not following. The folder decides about settings and order.
fn merge((data, vault): (&Path, &Vault), root: &Path, collection: &Collection, mine: Nodes, base: Base, disk: Scan, join: bool) -> Result<Synced, String> {
    let root_id = &collection.id;
    let mut out = Synced::default();
    let mut nodes = Nodes::new();
    // A file can go and come back, as when Git changes branches. Its credentials wait for it here.
    let waiting_file = base_path(data, root_id).with_extension("dat");
    let before: HashMap<String, Secrets> = vault.read_file(&waiting_file).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let mut waiting = before.clone();
    let compare = |n: &Node| Node { tidy: tidy(n.kind, &shared(&n.value)), ..n.clone() }.hash();
    let ids: Vec<String> = mine.keys().chain(disk.found.keys().filter(|id| !mine.contains_key(*id))).cloned().collect();
    for id in ids {
        if nodes.contains_key(&id) {
            continue;
        }
        let (m, d) = (mine.get(&id), disk.found.get(&id).map(|d| &d.node));
        if disk.unreadable.contains_key(&id) {
            if let Some(m) = m {
                nodes.insert(id.clone(), m.clone());
            }
            continue;
        }
        let last = base.nodes.get(&id).map(|b| b.hash.as_str());
        let (mh, dh) = (m.map(compare), d.map(Node::hash));
        let theirs = |d: &Node| match m {
            Some(m) => Node { value: with_secrets(d.value.clone(), &secrets_of(&m.value)), ..d.clone() },
            None => Node { value: with_secrets(d.value.clone(), before.get(&id).unwrap_or(&Secrets::new())), ..d.clone() },
        };
        if m.is_some() && d.is_some() {
            waiting.remove(&id);
        }
        let kept = match (m, d) {
            (Some(m), Some(_)) if mh == dh => Some(m.clone()),
            (Some(_), Some(d)) if mh.as_deref() == last => Some(theirs(d)),
            (Some(m), Some(_)) if dh.as_deref() == last => Some(m.clone()),
            (Some(m), Some(d)) if m.kind == Kind::Request && d.kind == Kind::Request => {
                // Both changed. The file keeps its place, and ours goes beside it.
                // The same id every time, so asking again before the app has taken this in does not make another copy.
                let copy = secret::hash(&format!("{id} {}", m.value))[..32].to_string();
                let mut value = m.value.clone();
                value["id"] = copy.clone().into();
                value["name"] = format!("{} (your version)", m.name()).into();
                out.notes.push(format!("\"{}\" was changed here and in the folder. Both are kept: yours is \"{} (your version)\".", m.name(), m.name()));
                let tidy = tidy(m.kind, &shared(&value));
                nodes.insert(copy, Node { value, tidy, ..m.clone() });
                Some(theirs(d))
            }
            (Some(m), Some(d)) if join => {
                out.notes.push(format!("The settings of \"{}\" were different in the folder. The folder's are used now.", m.name()));
                Some(theirs(d))
            }
            (Some(m), Some(_)) => {
                out.notes.push(format!("The settings of \"{}\" were changed here and in the folder. Yours were kept.", m.name()));
                Some(m.clone())
            }
            // Gone from the folder, and not changed here since.
            (Some(m), None) if last.is_some() && mh.as_deref() == last => {
                out.removed.push(m.name().into());
                let secrets = secrets_of(&m.value);
                if !secrets.is_empty() {
                    waiting.insert(id.clone(), secrets);
                }
                None
            }
            (Some(m), None) => Some(m.clone()),
            // Deleted here, and not changed in the folder since.
            (None, Some(_)) if last.is_some() && dh.as_deref() == last => None,
            (None, Some(d)) => Some(theirs(d)),
            (None, None) => None,
        };
        if let Some(mut node) = kept {
            node.tidy = tidy(node.kind, &shared(&node.value));
            nodes.insert(id, node);
        }
    }
    if waiting != before {
        vault.write_file(&waiting_file, &json!(waiting))?;
    }
    place(&mut nodes, root_id, &mine, &disk, &base, join);

    // Which file each item belongs in.
    let mut paths = BTreeMap::new();
    layout(root_id, Path::new(""), &nodes, &disk, &mut paths);
    let order = |id: &String| -> Vec<String> { nodes[id].children.iter().map(|c| label(&paths[c], nodes[c].kind)).collect() };
    let mut writes = vec![];
    for (id, path) in &paths {
        if disk.unreadable.contains_key(id) {
            continue;
        }
        let (node, was) = (&nodes[id], disk.found.get(id));
        let listed = order(id);
        let same = was.is_some_and(|w| w.path == *path && !w.raw.is_empty() && w.node.tidy == node.tidy && w.order == listed && w.raw.contains(id.as_str()));
        if !same {
            writes.push((path.clone(), text_of(id, node, &listed)?, was.filter(|w| w.path == *path && !w.raw.is_empty()).map(|w| w.raw.clone())));
        }
    }
    let gone: Vec<_> = disk.found.iter().filter(|(id, d)| !d.raw.is_empty() && paths.get(*id) != Some(&d.path)).map(|(_, d)| (d.path.clone(), d.raw.clone())).collect();
    apply(root, &writes, &gone)?;

    // Only what the app has too is settled. What it still has to take in is compared again next time, so an edit made
    // meanwhile cannot pass for a newer version of it.
    let mut settled: HashMap<String, BaseNode> = HashMap::new();
    for (id, path) in &paths {
        let (node, old) = (&nodes[id], base.nodes.get(id));
        let same = !disk.unreadable.contains_key(id) && mine.get(id).is_some_and(|m| compare(m) == node.hash());
        let same_order = mine.get(id).is_some_and(|m| m.children == node.children);
        let hash = if same { Some(node.hash()) } else { old.map(|b| b.hash.clone()) };
        if let Some(hash) = hash {
            let children = if same_order { node.children.clone() } else { old.map(|b| b.children.clone()).unwrap_or_default() };
            settled.insert(id.clone(), BaseNode { hash, path: path.clone(), children });
        }
    }
    for (id, old) in &base.nodes {
        if mine.contains_key(id) && !nodes.contains_key(id) {
            settled.insert(id.clone(), old.clone());
        }
    }
    let next = serde_json::to_vec(&Base { nodes: settled }).map_err(|e| e.to_string())?;
    let file = base_path(data, root_id);
    let fail = |e: io::Error| format!("Could not save to {}: {e}", file.display());
    if fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) != serde_json::from_slice(&next).ok() {
        store::private_dir(&data.join("folders")).map_err(fail)?;
        store::write_atomic(&file, &next, 0o600).map_err(fail)?;
    }

    for path in disk.unreadable.values() {
        out.notes.push(format!("{} cannot be read, so it was left alone. If Git left conflict marks in it, fix those first.", path.display()));
    }
    out.collection = Collection { folder: collection.folder.clone(), ..build(&nodes, root_id)? };
    out.changed = json!(out.collection) != json!(collection);
    Ok(out)
}

/// Settles who is inside whom, and in what order.
fn place(nodes: &mut Nodes, root: &str, mine: &Nodes, disk: &Scan, base: &Base, join: bool) {
    // An item whose folder has gone, or folders put into each other on both sides, move to the top.
    let ids: Vec<String> = nodes.keys().filter(|id| *id != root).cloned().collect();
    let count = nodes.len();
    for id in &ids {
        let (mut at, mut steps) = (id.clone(), 0);
        while at != root && steps <= count {
            let parent = nodes[&at].parent.clone();
            let good = nodes.get(&parent).is_some_and(|p| p.kind != Kind::Request);
            if !good {
                break;
            }
            at = parent;
            steps += 1;
        }
        if at != root && let Some(n) = nodes.get_mut(id) {
            // Only the one that hangs loose moves. What is inside it comes along.
            if steps > count || at == *id {
                n.parent = root.into();
            }
        }
    }
    let containers: Vec<String> = nodes.iter().filter(|(_, n)| n.kind != Kind::Request).map(|(id, _)| id.clone()).collect();
    for id in containers {
        let ours = mine.get(&id).map(|n| n.children.clone()).unwrap_or_default();
        let theirs = disk.found.get(&id).map(|d| d.node.children.clone()).unwrap_or_default();
        // The side that changed the order decides. Ours when both did.
        let moved = !join && base.nodes.get(&id).is_none_or(|b| b.children != ours);
        let (first, second) = if mine.contains_key(&id) && (moved || theirs.is_empty()) { (ours, theirs) } else { (theirs, ours) };
        let mut children: Vec<String> = vec![];
        let inside: Vec<&String> = nodes.iter().filter(|(_, n)| n.parent == id).map(|(id, _)| id).collect();
        for child in first.iter().chain(&second).chain(inside.iter().copied()) {
            if nodes.get(child).is_some_and(|n| n.parent == id) && !children.contains(child) {
                children.push(child.clone());
            }
        }
        // A copy made for a conflict belongs right after the original.
        if let Some(n) = nodes.get_mut(&id) {
            n.children = children;
        }
    }
}

/// The name in the folder's list: without the ending, or the directory's own.
fn label(path: &Path, kind: Kind) -> String {
    let path = if kind == Kind::Request { path } else { path.parent().unwrap_or(path) };
    let part = if kind == Kind::Request { path.file_stem() } else { path.file_name() };
    part.unwrap_or_default().to_string_lossy().into_owned()
}
fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || r#"/\:<>"|?*"#.contains(c) { '-' } else { c }).collect();
    let short: String = clean.trim().trim_start_matches('.').chars().take(60).collect();
    let short = short.trim().trim_end_matches('.');
    if short.is_empty() { "Untitled".into() } else { short.into() }
}
/// Files keep their names until the item is renamed or moved, whatever they are called.
fn layout(id: &str, dir: &Path, nodes: &Nodes, disk: &Scan, paths: &mut BTreeMap<String, PathBuf>) {
    let node = &nodes[id];
    if node.kind == Kind::Collection {
        paths.insert(id.into(), ROOT.into());
    }
    let mut used: HashSet<String> = ["yonder", "folder", "node_modules"].map(String::from).into();
    let mut chosen = HashMap::new();
    let known: HashSet<PathBuf> = disk.found.values().map(|d| lower(if d.node.kind == Kind::Request { &d.path } else { d.path.parent().unwrap_or(&d.path) })).collect();
    let place_of = |c: &String| disk.found.get(c).map(|d| (d.path.clone(), d.node.kind)).or(disk.unreadable.get(c).map(|p| (p.clone(), nodes[c].kind)));
    for child in &node.children {
        let n = &nodes[child];
        let Some((path, kind)) = place_of(child) else { continue };
        let stays = disk.unreadable.contains_key(child) || disk.found.get(child).is_some_and(|d| d.node.name() == n.name() && d.node.parent == *id);
        // Changing only capitals gives the same file on a Mac.
        let same_file = disk.found.get(child).is_some_and(|d| d.node.parent == *id && file_name(n.name()).to_lowercase() == label(&path, kind).to_lowercase());
        let own = label(&path, kind);
        if (stays || same_file) && used.insert(own.to_lowercase()) {
            chosen.insert(child.clone(), own);
        }
    }
    for child in &node.children {
        if chosen.contains_key(child) {
            continue;
        }
        let base = file_name(nodes[child].name());
        let mut own = base.clone();
        let mut n = 1;
        let free = |own: &str, used: &HashSet<String>| {
            let foreign = |p: PathBuf| disk.taken.contains(&lower(&p)) && !known.contains(&lower(&p));
            !used.contains(&own.to_lowercase()) && !foreign(dir.join(own)) && !foreign(dir.join(format!("{own}.yaml")))
        };
        while !free(&own, &used) {
            n += 1;
            own = format!("{base} {n}");
        }
        used.insert(own.to_lowercase());
        chosen.insert(child.clone(), own);
    }
    for child in &node.children {
        let own = &chosen[child];
        if nodes[child].kind == Kind::Request {
            paths.insert(child.clone(), dir.join(format!("{own}.yaml")));
        } else {
            paths.insert(child.clone(), dir.join(own).join(FOLDER));
            layout(child, &dir.join(own), nodes, disk, paths);
        }
    }
}

/// Writes first and deletes after, so stopping halfway leaves too much rather than too little.
fn apply(root: &Path, writes: &[(PathBuf, String, Option<String>)], gone: &[(PathBuf, String)]) -> Result<(), String> {
    let fail = |path: &Path, e: io::Error| format!("Could not write {}: {e}", path.display());
    let changed = |path: &Path, was: &Option<String>| fs::read_to_string(path).ok() != *was;
    let moving: HashSet<PathBuf> = gone.iter().map(|(p, _)| lower(p)).collect();
    // Someone else may have written since we looked. The next sync sees that.
    for (path, _, was) in writes {
        if changed(&root.join(path), was) && !moving.contains(&lower(path)) {
            return Err(format!("{} changed while it was being saved. Trying again shortly.", path.display()));
        }
    }
    let mut written = HashSet::new();
    let identity = |p: &Path| fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    for (path, text, _) in writes {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap_or(root)).map_err(|e| fail(&path, e))?;
        store::write_atomic(&path, text.as_bytes(), 0o644).map_err(|e| fail(&path, e))?;
        written.extend(identity(&path));
    }
    let mut dirs: Vec<PathBuf> = vec![];
    for (path, raw) in gone {
        let path = root.join(path);
        if !identity(&path).is_some_and(|i| written.contains(&i)) && fs::read_to_string(&path).is_ok_and(|now| now == *raw) {
            fs::remove_file(&path).map_err(|e| fail(&path, e))?;
            dirs.extend(path.parent().map(PathBuf::from));
        }
    }
    // Innermost first. Only empty ones go.
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for dir in dirs.iter().filter(|d| *d != root) {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

/// Starts keeping a collection as files, in a new folder inside `parent`.
pub fn start(data: &Path, vault: &Vault, collection: &Collection, parent: &Path) -> Result<Synced, String> {
    let root = parent.join(file_name(&collection.name));
    if fs::read_dir(&root).is_ok_and(|mut d| d.next().is_some()) || root.is_file() {
        return Err(if root.join(ROOT).exists() {
            format!("{} already holds a collection. Use Open folder in Import instead.", root.display())
        } else {
            format!("{} already exists and is not empty. Rename the collection, or choose another place.", root.display())
        });
    }
    let fail = |e: io::Error| format!("Could not write to {}: {e}", root.display());
    fs::create_dir_all(&root).map_err(fail)?;
    forget(data, &collection.id);
    let collection = Collection { folder: Some(root.to_string_lossy().into_owned()), ..collection.clone() };
    // Something to sync with: the rest follows from "not in the folder yet".
    let head = Node::new(Kind::Collection, "", shared(&json!(Collection { items: vec![], ..collection.clone() })), vec![]);
    store::write_atomic(&root.join(ROOT), text_of(&collection.id, &head, &[])?.as_bytes(), 0o644).map_err(fail)?;
    let mut done = sync(data, vault, &collection)?;
    done.changed = true;
    Ok(done)
}

/// Reads a folder someone else, or an earlier Yonder, made. When it is one of `ours`, that one joins it.
pub fn open(data: &Path, vault: &Vault, root: &Path, ours: &[Collection]) -> Result<Synced, String> {
    if !root.join(ROOT).exists() {
        return Err(format!("{} has no {ROOT}, so it is not a Yonder collection.", root.display()));
    }
    let (id, disk) = scan(root, &Base::default())?;
    let folder = Some(root.to_string_lossy().into_owned());
    if let Some(own) = ours.iter().find(|c| c.id == id) {
        if let Some(other) = &own.folder {
            return Err(format!("You already have \"{}\", kept in {other}.", own.name));
        }
        forget(data, &id);
        let own = Collection { folder, ..own.clone() };
        let mut done = merge((data, vault), root, &own, flatten(&own), Base::default(), disk, true)?;
        done.changed = true;
        return Ok(done);
    }
    forget(data, &id);
    let collection = Collection { folder, ..serde_json::from_value(disk.found[&id].node.value.clone()).map_err(|e| e.to_string())? };
    let mut mine = flatten(&collection);
    mine.retain(|other, _| *other == id);
    let mut done = merge((data, vault), root, &collection, mine, Base::default(), disk, true)?;
    done.changed = true;
    Ok(done)
}

/// Stops following the folder. The files stay.
pub fn forget(data: &Path, id: &str) {
    let _ = fs::remove_file(base_path(data, id));
}
