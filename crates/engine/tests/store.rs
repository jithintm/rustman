use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use engine::{model::*, store};

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}
fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}
fn sample() -> State {
    let request = Request { url: "https://a.dev".into(), ..Default::default() };
    let folder = Folder { items: vec![Item::Request(request)], ..Default::default() };
    let collection = Collection { items: vec![Item::Folder(folder)], ..Default::default() };
    State { collections: vec![collection], settings: serde_json::json!({"split": 0.5, "n": 3}), ..Default::default() }
}
fn json(state: &State) -> String {
    serde_json::to_string(state).unwrap()
}

#[test]
fn missing_file_is_default_and_round_trips_privately() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    let loaded = store::load(&dir).unwrap();
    assert!(loaded.warning.is_none() && loaded.state.collections.is_empty());

    let state = sample();
    store::save(&dir, &state).unwrap();
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("state.json")), 0o600);
    let loaded = store::load(&dir).unwrap();
    assert_eq!(loaded.warning, None);
    assert_eq!(json(&loaded.state), json(&state));
}

#[test]
fn save_keeps_one_backup_and_no_temp_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for name in ["one", "two", "three"] {
        let mut state = sample();
        state.collections[0].name = name.into();
        store::save(dir, &state).unwrap();
    }
    assert_eq!(files(dir), ["state.backup.json", "state.json"]);
    assert!(fs::read_to_string(dir.join("state.backup.json")).unwrap().contains("\"two\""));
    assert_eq!(mode(&dir.join("state.backup.json")), 0o600);
}

#[test]
fn failed_save_leaves_the_old_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("d");
    store::save(&dir, &sample()).unwrap();
    let before = fs::read(dir.join("state.json")).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    let result = store::save(&dir, &State::default());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read(dir.join("state.json")).unwrap(), before);
}

#[test]
fn history_is_capped_to_the_newest() {
    let tmp = tempfile::tempdir().unwrap();
    let entry = |at| HistoryEntry { id: format!("{at}"), at, ..Default::default() };
    let state = State { history: (0..600).rev().map(entry).collect(), ..Default::default() };
    store::save(tmp.path(), &state).unwrap();
    let history = store::load(tmp.path()).unwrap().state.history;
    assert_eq!((history.len(), history[0].at, history[499].at), (500, 599, 100));
}

#[test]
fn saved_entries_outlive_the_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let entry = |at| HistoryEntry { id: format!("{at}"), at, saved: at < 2, ..Default::default() };
    let state = State { history: (0..600).rev().map(entry).collect(), ..Default::default() };
    store::save(tmp.path(), &state).unwrap();
    let history = store::load(tmp.path()).unwrap().state.history;
    assert_eq!((history.len(), history[497].at, history[498].at, history[499].at), (500, 102, 1, 0));
}

#[test]
fn a_response_is_kept_privately_and_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let response = serde_json::json!({"http": {"body": "{}"}});
    store::keep_response(dir, "a-1", &response).unwrap();
    assert_eq!(store::kept_response(dir, "a-1").unwrap(), response);
    assert_eq!((mode(&dir.join("responses")), mode(&dir.join("responses/a-1.json"))), (0o700, 0o600));
    fs::write(store::kept_body(dir, "a-1").unwrap(), "all").unwrap();
    store::drop_response(dir, "a-1").unwrap();
    store::drop_response(dir, "a-1").unwrap();
    assert!(files(&dir.join("responses")).is_empty());
    for id in ["", "../state", "a/b", "a.b"] {
        assert!(store::kept_body(dir, id).is_err() && store::drop_response(dir, id).is_err(), "{id}");
    }
}

#[test]
fn damaged_and_newer_files_are_set_aside() {
    for bad in [&b"{\"version\": 2, \"collec"[..], b"{\"version\": 9}", b"[1]", b"{}", b"\xff\xfe", b"{\"version\": 2, \"history\": 4}"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("state.json"), bad).unwrap();
        let loaded = store::load(dir).unwrap();
        let names = files(dir);
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(names[0].starts_with("state.damaged-"));
        assert!(loaded.warning.unwrap().contains(dir.join(&names[0]).to_str().unwrap()));
        assert_eq!(fs::read(dir.join(&names[0])).unwrap(), bad);
        assert!(loaded.state.collections.is_empty());

        // A second bad file must not overwrite the first.
        fs::write(dir.join("state.json"), "nope").unwrap();
        store::load(dir).unwrap();
        assert_eq!(files(dir).len(), 2);
    }
}

#[test]
fn migrates_every_v1_variant() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let original = include_str!("fixtures/v1.json");
    fs::write(dir.join("state.json"), original).unwrap();
    let loaded = store::load(dir).unwrap();
    assert_eq!(fs::read_to_string(dir.join("state.v1.json")).unwrap(), original);
    assert_eq!(mode(&dir.join("state.v1.json")), 0o600);
    let warning = loaded.warning.unwrap();
    assert!(warning.contains("\"broken\"") && warning.contains("history entry"), "{warning}");

    let state = loaded.state;
    assert_eq!((state.version, state.collections.len()), (2, 2));
    let shop = &state.collections[0];
    let Item::Folder(admin) = &shop.items[0] else { panic!() };
    let requests: Vec<&Request> = admin.items.iter().chain(&shop.items[1..]).map(|i| match i {
        Item::Request(r) => r,
        _ => panic!(),
    }).collect();
    let [form, header, grpc, none, bearer, basic] = requests[..] else { panic!("{}", requests.len()) };

    assert_eq!((none.auth.mode, none.body.mode, none.method.as_str()), (AuthMode::None, BodyMode::None, "GET"));
    assert_eq!((none.params.len(), none.params[0].enabled, none.headers.len()), (1, false, 2));
    assert_eq!((bearer.auth.mode, bearer.auth.token.as_str(), bearer.body.mode, bearer.body.json.as_str()), (AuthMode::Bearer, "tok", BodyMode::Json, "{\"a\":1}"));
    assert_eq!((basic.auth.mode, basic.auth.password.as_str(), basic.body.mode, basic.body.text.as_str()), (AuthMode::Basic, "p", BodyMode::Text, "hi"));
    assert_eq!((form.auth.mode, form.auth.place, form.body.mode, form.body.form.len()), (AuthMode::ApiKey, KeyPlace::Query, BodyMode::Form, 1));
    assert_eq!((header.auth.place, header.auth.key.as_str()), (KeyPlace::Header, "X-Key"));
    assert_eq!((grpc.protocol, grpc.url.as_str(), grpc.grpc.tls), (Protocol::Grpc, "https://g.dev:443", true));
    assert_eq!((grpc.grpc.service.as_str(), grpc.grpc.method.as_str(), grpc.grpc.message.as_str(), grpc.grpc.metadata.len()), ("pkg.S", "M", "{}", 1));

    assert_eq!(state.environments.len(), 1);
    let keys: Vec<_> = state.environments[0].variables.iter().map(|v| v.key.as_str()).collect();
    assert_eq!(keys, ["a", "z"]);
    assert_eq!(state.active_env_id.as_ref(), Some(&state.environments[0].id));
    let history: Vec<_> = state.history.iter().map(|h| (h.request.name.as_str(), h.status, h.elapsed_ms, h.at)).collect();
    assert_eq!(history, [("newer", 500, 34, 0), ("older", 200, 12, 0)]);

    // Loading again without saving keeps a single copy.
    store::load(dir).unwrap();
    assert_eq!(files(dir), ["state.json", "state.v1.json"]);
}

#[test]
fn a_damaged_file_that_cannot_be_moved_is_an_error_and_stays() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("state.json"), "{broken").unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
    let result = store::load(dir);
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read_to_string(dir.join("state.json")).unwrap(), "{broken");
}

#[test]
fn a_damaged_file_falls_back_to_the_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let good = sample();
    store::save(dir, &good).unwrap();
    store::save(dir, &good).unwrap();
    fs::write(dir.join("state.json"), "").unwrap();
    let loaded = store::load(dir).unwrap();
    assert_eq!(json(&loaded.state), json(&good));
    assert!(loaded.warning.unwrap().contains("restored"));
    for _ in 0..3 {
        store::save(dir, &State::default()).unwrap();
    }
    let kept = files(dir).into_iter().find(|n| n.starts_with("state.kept-")).unwrap();
    assert!(fs::read_to_string(dir.join(kept)).unwrap().contains("\"version\": 2"));
}

#[test]
fn a_state_too_deep_to_load_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let good = sample();
    store::save(tmp.path(), &good).unwrap();
    let mut items = vec![];
    for _ in 0..80 {
        items = vec![Item::Folder(Folder { items, ..Default::default() })];
    }
    let deep = State { collections: vec![Collection { items, ..Default::default() }], ..Default::default() };
    assert!(store::save(tmp.path(), &deep).is_err());
    assert_eq!(json(&store::load(tmp.path()).unwrap().state), json(&good));
}
