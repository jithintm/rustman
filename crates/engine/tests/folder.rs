use std::{fs, path::{Path, PathBuf}};

use engine::{folder::{self, Synced}, model::*, secret::{Keys, Vault}};

/// Always the same key, so every run can read what an earlier one wrote.
struct Fixed;
impl Keys for Fixed {
    fn read(&self) -> Result<Option<String>, String> {
        Ok(Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into()))
    }
    fn create(&self, _: &str) -> Result<(), String> {
        unreachable!()
    }
}
fn vault() -> Vault {
    Vault::new(Fixed)
}

struct Place {
    _tmp: tempfile::TempDir,
    data: PathBuf,
    parent: PathBuf,
}
fn place() -> Place {
    let tmp = tempfile::tempdir().unwrap();
    let (data, parent) = (tmp.path().join("data"), tmp.path().join("repo"));
    fs::create_dir_all(&parent).unwrap();
    Place { _tmp: tmp, data, parent }
}
fn req(name: &str) -> Request {
    Request { name: name.into(), url: format!("https://a.dev/{name}"), ..Default::default() }
}
fn sample() -> Collection {
    let body = Body { mode: BodyMode::Json, json: "{\n  \"a\": 1\n}".into(), ..Default::default() };
    let secret = Request { headers: vec![KeyValue::new("Authorization", "Bearer s-one"), KeyValue::new("Accept", "text/html")], auth: Auth { mode: AuthMode::Basic, username: "me".into(), password: "s-two".into(), ..Default::default() }, ..req("Secret") };
    Collection {
        name: "Shop: API/v1".into(),
        auth: Auth { mode: AuthMode::Bearer, token: "s-three".into(), ..Default::default() },
        variables: vec![KeyValue { secret: true, ..KeyValue::new("pin", "s-four") }, KeyValue::new("base", "https://a.dev")],
        items: vec![
            Item::Request(Request { method: "POST".into(), body, url: "https://a.dev/zed?api_key=s-five".into(), ..req("Zed") }),
            Item::Folder(Folder { name: "Users".into(), items: vec![Item::Request(req("List")), Item::Request(secret)], ..Default::default() }),
            Item::Request(req("Apple")),
        ],
        ..Default::default()
    }
}
fn tree(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if e.is_dir() { walk(root, &e, out) } else { out.push(e.strip_prefix(root).unwrap().to_string_lossy().into_owned()) }
        }
    }
    let mut out = vec![];
    walk(dir, dir, &mut out);
    out.sort();
    out
}
fn names(items: &[Item]) -> Vec<String> {
    items.iter().map(|i| match i { Item::Request(r) => r.name.clone(), Item::Folder(f) => format!("{}({})", f.name, names(&f.items).join(",")) }).collect()
}
fn json(c: &Collection) -> String {
    serde_json::to_string(c).unwrap()
}
fn started(p: &Place) -> (Collection, PathBuf) {
    let done = folder::start(&p.data, &vault(), &sample(), &p.parent).unwrap();
    let root = PathBuf::from(done.collection.folder.clone().unwrap());
    (done.collection, root)
}
fn sync(p: &Place, c: &Collection) -> Synced {
    folder::sync(&p.data, &vault(), c).unwrap()
}
fn quiet(p: &Place, c: &Collection) {
    let s = sync(p, c);
    assert!(!s.changed && s.notes.is_empty() && s.removed.is_empty(), "{:?} {:?}\n{}\n{}", s.notes, s.removed, json(c), json(&s.collection));
}
fn edit(path: PathBuf, from: &str, to: &str) {
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{text}");
    fs::write(path, text.replace(from, to)).unwrap();
}
fn request<'a>(c: &'a mut Collection, name: &str) -> &'a mut Request {
    fn find<'a>(items: &'a mut [Item], name: &str) -> Option<&'a mut Request> {
        items.iter_mut().find_map(|i| match i { Item::Request(r) => (r.name == name).then_some(r), Item::Folder(f) => find(&mut f.items, name) })
    }
    find(&mut c.items, name).unwrap()
}

#[test]
fn files_are_readable_and_hold_no_credentials() {
    let p = place();
    let (c, root) = started(&p);
    assert_eq!(root.file_name().unwrap(), "Shop- API-v1");
    assert_eq!(tree(&root), ["Apple.yaml", "Users/List.yaml", "Users/Secret.yaml", "Users/folder.yaml", "Zed.yaml", "yonder.yaml"]);
    let all: String = tree(&root).iter().map(|f| fs::read_to_string(root.join(f)).unwrap()).collect();
    assert!(!all.contains("s-"), "{all}");
    let zed = fs::read_to_string(root.join("Zed.yaml")).unwrap();
    let id = &request(&mut c.clone(), "Zed").id.clone();
    assert_eq!(zed, format!("name: Zed\nmethod: POST\nurl: https://a.dev/zed?api_key=\nbody:\n  mode: json\n  json: |-\n    {{\n      \"a\": 1\n    }}\nid: {id}\n"));
    // The app keeps them, and nothing is written again without a reason.
    assert!(["s-one", "s-two", "s-three", "s-four", "s-five"].iter().all(|s| json(&c).contains(s)));
    let before = folder::stamp(&root);
    quiet(&p, &c);
    assert_eq!(folder::stamp(&root), before);
    assert!(folder::start(&p.data, &vault(), &sample(), &p.parent).unwrap_err().contains("already holds"));
}

#[test]
fn someone_else_opens_it_and_sees_the_same_without_secrets() {
    let p = place();
    let (c, root) = started(&p);
    let theirs = folder::open(&p.data.join("other"), &vault(), &root, &[]).unwrap().collection;
    assert_eq!((theirs.name.as_str(), names(&theirs.items), theirs.id == c.id), ("Shop: API/v1", names(&c.items), true));
    assert_eq!(names(&c.items), ["Zed", "Users(List,Secret)", "Apple"]);
    assert!(!json(&theirs).contains("s-"));
    // They type in their own. It stays with them, and ours with us.
    let mut theirs = theirs;
    theirs.auth.token = "s-theirs".into();
    let there = folder::sync(&p.data.join("other"), &vault(), &theirs).unwrap();
    assert!(!there.changed && there.collection.auth.token == "s-theirs");
    quiet(&p, &c);
}

#[test]
fn a_change_on_one_side_reaches_the_other() {
    let p = place();
    let (mut c, root) = started(&p);
    request(&mut c, "Zed").method = "PUT".into();
    quiet(&p, &c);
    assert!(fs::read_to_string(root.join("Zed.yaml")).unwrap().contains("method: PUT"));

    edit(root.join("Users/Secret.yaml"), "https://a.dev/Secret", "https://new.dev");
    let s = sync(&p, &c);
    let mut c = s.collection;
    let r = request(&mut c, "Secret");
    assert!(s.changed && r.url == "https://new.dev" && r.auth.password == "s-two" && r.headers[0].value == "Bearer s-one");
    quiet(&p, &c);

    // Both, in different files.
    request(&mut c, "Apple").method = "DELETE".into();
    edit(root.join("yonder.yaml"), "value: https://a.dev", "value: https://b.dev");
    let c = sync(&p, &c).collection;
    assert_eq!((c.variables[1].value.as_str(), c.variables[0].value.as_str(), c.auth.token.as_str()), ("https://b.dev", "s-four", "s-three"));
    assert!(fs::read_to_string(root.join("Apple.yaml")).unwrap().contains("DELETE"));
    quiet(&p, &c);
}

#[test]
fn a_conflict_keeps_both() {
    let p = place();
    let (mut c, root) = started(&p);
    request(&mut c, "List").url = "https://mine".into();
    edit(root.join("Users/List.yaml"), "https://a.dev/List", "https://theirs");
    // Asked twice, because the first answer came too late.
    sync(&p, &c);
    let s = sync(&p, &c);
    let mut c = s.collection;
    assert_eq!(names(&c.items)[1], "Users(List,Secret,List (your version))");
    assert!(s.notes[0].contains("Both are kept"));
    assert_eq!((request(&mut c, "List").url.clone(), request(&mut c, "List (your version)").url.clone()), ("https://theirs".to_string(), "https://mine".to_string()));
    assert!(root.join("Users/List (your version).yaml").exists());
    quiet(&p, &c);
    // The same change on both sides is not a conflict.
    request(&mut c, "Apple").method = "PUT".into();
    edit(root.join("Apple.yaml"), "method: GET", "method: PUT");
    quiet(&p, &c);
}

#[test]
fn deleting_moving_renaming_and_ordering() {
    let p = place();
    let (mut c, root) = started(&p);
    fs::write(root.join("README.md"), "mine").unwrap();
    fs::write(root.join("Users/notes.txt"), "mine").unwrap();
    fs::write(root.join("docker-compose.yaml"), "services: {}\n").unwrap();
    // In the app: delete one, rename one, only change capitals of one, move one out.
    let Item::Folder(users) = &mut c.items[1] else { panic!() };
    let list = users.items.remove(0);
    users.name = "People".into();
    c.items.insert(0, list);
    c.items.retain(|i| !matches!(i, Item::Request(r) if r.name == "Apple"));
    request(&mut c, "Zed").name = "ZED".into();
    request(&mut c, "List").name = "docker-compose".into();
    quiet(&p, &c);
    assert_eq!(tree(&root), ["People/Secret.yaml", "People/folder.yaml", "README.md", "Users/notes.txt", "Zed.yaml", "docker-compose 2.yaml", "docker-compose.yaml", "yonder.yaml"]);
    assert_eq!(fs::read_to_string(root.join("docker-compose.yaml")).unwrap(), "services: {}\n");
    quiet(&p, &c);

    // In the folder: delete one, add one by hand, copy one, change the order.
    fs::remove_file(root.join("People/Secret.yaml")).unwrap();
    fs::write(root.join("People/By hand.yaml"), "url: https://hand\nheaders:\n  - key: X-N\n    value: 5\n").unwrap();
    fs::copy(root.join("Zed.yaml"), root.join("A copy.yaml")).unwrap();
    edit(root.join("yonder.yaml"), "- docker-compose 2\n- Zed\n- People\n", "- People\n- Zed\n- docker-compose 2\n");
    let s = sync(&p, &c);
    assert_eq!(s.removed, ["Secret"]);
    let mut c = s.collection;
    assert_eq!(names(&c.items), ["People(By hand)", "ZED", "docker-compose", "ZED"]);
    assert_eq!(request(&mut c, "By hand").headers[0].value, "5");
    let (Item::Request(a), Item::Request(b)) = (&c.items[1], &c.items[3]) else { panic!() };
    assert_ne!(a.id, b.id);
    quiet(&p, &c);
    // Two names swapped.
    c.items.push(Item::Request(req("one")));
    c.items.push(Item::Request(req("two")));
    quiet(&p, &c);
    request(&mut c, "one").name = "tmp".into();
    request(&mut c, "two").name = "one".into();
    request(&mut c, "tmp").name = "two".into();
    quiet(&p, &c);
    assert!(fs::read_to_string(root.join("one.yaml")).unwrap().contains("https://a.dev/two"));
}

#[test]
fn deleted_on_one_side_but_changed_on_the_other_stays() {
    let p = place();
    let (mut c, root) = started(&p);
    fs::remove_file(root.join("Zed.yaml")).unwrap();
    request(&mut c, "Zed").method = "PATCH".into();
    edit(root.join("Apple.yaml"), "method: GET", "method: HEAD");
    c.items.retain(|i| !matches!(i, Item::Request(r) if r.name == "Apple"));
    let mut c = sync(&p, &c).collection;
    assert_eq!((request(&mut c, "Zed").method.clone(), request(&mut c, "Apple").method.clone()), ("PATCH".into(), "HEAD".into()));
    assert!(root.join("Zed.yaml").exists());
    quiet(&p, &c);
}

#[test]
fn what_cannot_be_read_is_never_a_deletion() {
    let p = place();
    let (mut c, root) = started(&p);
    let conflict = "<<<<<<< HEAD\nname: x\n=======\nname: y\n>>>>>>> b\n";
    for file in ["Zed.yaml", "Users/folder.yaml"] {
        let good = fs::read_to_string(root.join(file)).unwrap();
        fs::write(root.join(file), conflict).unwrap();
        let s = sync(&p, &c);
        assert!(!s.changed && s.notes.len() == 1 && s.notes[0].contains(file), "{:?}", s.notes);
        assert_eq!(fs::read_to_string(root.join(file)).unwrap(), conflict);
        fs::write(root.join(file), good).unwrap();
        quiet(&p, &c);
    }
    // The whole folder, or only its main file.
    let away = p.parent.join("away");
    fs::rename(&root, &away).unwrap();
    request(&mut c, "Zed").method = "PUT".into();
    assert!(folder::sync(&p.data, &vault(), &c).unwrap_err().contains("is not there"));
    assert!(!root.exists());
    fs::rename(&away, &root).unwrap();
    let main = fs::read_to_string(root.join("yonder.yaml")).unwrap();
    for bad in [conflict, "yonder: 2\n", "[]"] {
        fs::write(root.join("yonder.yaml"), bad).unwrap();
        let before = folder::stamp(&root);
        assert!(folder::sync(&p.data, &vault(), &c).is_err());
        assert_eq!(folder::stamp(&root), before);
    }
    fs::write(root.join("yonder.yaml"), main).unwrap();
    quiet(&p, &c);
    assert!(fs::read_to_string(root.join("Zed.yaml")).unwrap().contains("PUT"));
}

#[test]
fn a_credential_typed_into_a_file_moves_to_the_app() {
    let p = place();
    let (c, root) = started(&p);
    edit(root.join("yonder.yaml"), "mode: bearer", "mode: bearer\n  token: s-new");
    let c = sync(&p, &c).collection;
    assert_eq!(c.auth.token, "s-new");
    assert!(!fs::read_to_string(root.join("yonder.yaml")).unwrap().contains("s-new"));
    quiet(&p, &c);
}

#[test]
fn folders_put_into_each_other_do_not_disappear() {
    let p = place();
    let folder_ = |n: &str| Item::Folder(Folder { name: n.into(), items: vec![Item::Request(req(&format!("in {n}")))], ..Default::default() });
    let done = folder::start(&p.data, &vault(), &Collection { name: "c".into(), items: vec![folder_("a"), folder_("b")], ..Default::default() }, &p.parent).unwrap();
    let (mut c, root) = (done.collection, p.parent.join("c"));
    fs::rename(root.join("a"), root.join("b/a")).unwrap();
    let b = c.items.pop().unwrap();
    let Item::Folder(a) = &mut c.items[0] else { panic!() };
    a.items.push(b);
    let s = sync(&p, &c);
    let all = names(&s.collection.items).join(" ");
    assert!(all.contains("in a") && all.contains("in b"), "{all}");
    quiet(&p, &s.collection);
}

#[test]
fn an_edit_during_a_sync_does_not_undo_what_was_pulled() {
    let p = place();
    let (mut c, root) = started(&p);
    edit(root.join("Zed.yaml"), "method: POST", "method: PUT");
    fs::remove_file(root.join("Apple.yaml")).unwrap();
    // The answer is thrown away, because something else was edited meanwhile.
    assert!(sync(&p, &c).changed);
    request(&mut c, "List").method = "HEAD".into();
    let s = sync(&p, &c);
    let mut now = s.collection;
    assert!(s.notes.is_empty());
    assert_eq!((request(&mut now, "Zed").method.clone(), names(&now.items)), ("PUT".to_string(), vec!["Zed".to_string(), "Users(List,Secret)".into()]));
    assert!(fs::read_to_string(root.join("Users/List.yaml")).unwrap().contains("HEAD"));
    quiet(&p, &now);
}

#[test]
fn credentials_survive_what_happens_to_the_files() {
    let p = place();
    let (mut c, root) = started(&p);
    // Another branch without the file, and back again.
    let file = root.join("Users/Secret.yaml");
    let text = fs::read_to_string(&file).unwrap();
    fs::remove_file(&file).unwrap();
    c = sync(&p, &c).collection;
    quiet(&p, &c);
    assert!(!json(&c).contains("s-two"));
    fs::write(&file, text).unwrap();
    // The first answer comes too late, the second is used.
    sync(&p, &c);
    c = sync(&p, &c).collection;
    let r = request(&mut c, "Secret").clone();
    assert_eq!((r.auth.password.as_str(), r.headers[0].value.as_str()), ("s-two", "Bearer s-one"));
    quiet(&p, &c);
    for e in fs::read_dir(p.data.join("folders")).unwrap() {
        assert!(!String::from_utf8_lossy(&fs::read(e.unwrap().path()).unwrap()).contains("s-two"));
    }
    // Another path, one more parameter.
    edit(root.join("Zed.yaml"), "https://a.dev/zed?api_key=", "https://b.dev/z2?page=2&api_key=#x");
    c = sync(&p, &c).collection;
    assert_eq!(request(&mut c, "Zed").url, "https://b.dev/z2?page=2&api_key=s-five#x");
    quiet(&p, &c);
}

#[test]
fn joining_a_folder_again_does_not_undo_what_others_did() {
    let p = place();
    let (mut c, root) = started(&p);
    assert!(folder::open(&p.data, &vault(), &root, &[c.clone()]).unwrap_err().contains("already have"));
    folder::forget(&p.data, &c.id);
    c.folder = None;
    edit(root.join("yonder.yaml"), "value: https://a.dev", "value: https://theirs.dev");
    edit(root.join("Users/folder.yaml"), "name: Users", "name: Users\nauth:\n  mode: none");
    edit(root.join("Apple.yaml"), "method: GET", "method: PUT");
    request(&mut c, "List").method = "HEAD".into();
    let s = folder::open(&p.data, &vault(), &root, &[c]).unwrap();
    let mut c = s.collection;
    assert_eq!((c.variables[1].value.as_str(), c.variables[0].value.as_str(), c.auth.token.as_str()), ("https://theirs.dev", "s-four", "s-three"));
    assert!(matches!(&c.items.iter().find_map(|i| match i { Item::Folder(f) => Some(f), _ => None }).unwrap().auth.mode, AuthMode::None));
    assert_eq!(s.notes.len(), 4, "{:?}", s.notes);
    assert_eq!((request(&mut c, "Apple").method.clone(), request(&mut c, "Apple (your version)").method.clone()), ("PUT".into(), "GET".into()));
    assert_eq!((request(&mut c, "List").method.clone(), request(&mut c, "List (your version)").method.clone()), ("GET".into(), "HEAD".into()));
    assert!(fs::read_to_string(root.join("yonder.yaml")).unwrap().contains("theirs.dev"));
    quiet(&p, &c);
}
