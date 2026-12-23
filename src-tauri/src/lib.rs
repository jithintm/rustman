//! Tauri commands. Thin by design: the work happens in the engine crate.
#[cfg(target_os = "macos")]
mod bundle;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}},
};

use engine::{Sink, convert, folder, grpc, http::Http, model::*, oauth, secret::{Keychain, Vault}, store, ws};
use tauri::{AppHandle, Emitter, Manager, State as Shared, menu::*};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct Core {
    installed: engine::installed::Installed,
    /// Files saved from a table, which are the only ones the UI may open.
    saved: std::sync::Mutex<Vec<PathBuf>>,
    http: Http,
    running: Mutex<HashMap<String, CancellationToken>>,
    sockets: Mutex<HashMap<String, mpsc::UnboundedSender<String>>>,
    saving: Mutex<()>,
    /// Folder collections are read and written one at a time.
    syncing: Mutex<()>,
    vault: OnceLock<Arc<Vault>>,
    closing: AtomicBool,
}
impl Core {
    fn new() -> Self {
        let installed = engine::installed::Installed::new(std::env::current_exe().unwrap_or_default());
        Self { installed, saved: Default::default(), http: Default::default(), running: Default::default(), sockets: Default::default(), saving: Default::default(), syncing: Default::default(), vault: Default::default(), closing: Default::default() }
    }
    fn vault(&self, dir: &std::path::Path) -> Arc<Vault> {
        self.vault.get_or_init(|| Arc::new(Vault::new(Keychain::new(dir, std::env::var_os("RUSTMAN_DATA_DIR").is_none())))).clone()
    }
    fn start(&self, id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        if let Some(old) = self.running.lock().unwrap().insert(id.into(), token.clone()) {
            old.cancel();
        }
        token
    }
    fn finish(&self, id: &str) {
        self.running.lock().unwrap().remove(id);
    }
}

/// RUSTMAN_DATA_DIR points tests and development runs away from real data.
fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("RUSTMAN_DATA_DIR") {
        return Ok(dir.into());
    }
    Ok(app.path().data_dir().map_err(|e| e.to_string())?.join("rustman"))
}
fn sink(app: AppHandle) -> Sink {
    Arc::new(move |event| {
        let _ = app.emit("stream", event);
    })
}

/// `without_secrets` opens the data even though the Keychain does not give the key to its credentials.
#[tauri::command(async)]
fn load_state(app: AppHandle, core: Shared<'_, Core>, without_secrets: bool) -> Result<LoadResult, String> {
    let dir = data_dir(&app)?;
    let vault = core.vault(&dir);
    let loaded = store::load(&dir, &vault, without_secrets)?;
    core.http.set_network(loaded.state.network.clone());
    let file = dir.join("tokens.dat");
    let saved = vault.read_file(&file);
    core.http.restore_tokens(saved, Box::new(move |all| {
        // Without a key they last until Yonder quits.
        let _ = vault.write_file(&file, &all);
    }));
    Ok(loaded)
}
/// Why passwords and tokens are not encrypted on disk, if they are not.
#[tauri::command(async)]
fn unprotected(app: AppHandle, core: Shared<'_, Core>) -> Result<Option<String>, String> {
    let vault = core.vault(&data_dir(&app)?);
    vault.ready();
    Ok(vault.problem())
}
#[tauri::command]
fn set_network(core: Shared<'_, Core>, network: Network) {
    core.http.set_network(network);
}
#[tauri::command(async)]
fn save_state(app: AppHandle, core: Shared<'_, Core>, state: State) -> Result<(), String> {
    let _one_at_a_time = core.saving.lock().unwrap();
    let dir = data_dir(&app)?;
    store::save(&dir, &state, &core.vault(&dir))?;
    // The next close may wait for a save again.
    core.closing.store(false, Ordering::Relaxed);
    Ok(())
}
#[tauri::command]
async fn http_send(app: AppHandle, core: Shared<'_, Core>, id: String, request: Request, vars: Vars) -> Result<HttpResponse, String> {
    let token = core.start(&id);
    let result = core.http.send(&id, &request, &vars, token, sink(app)).await;
    core.finish(&id);
    result
}
#[tauri::command]
async fn save_response_body(app: AppHandle, core: Shared<'_, Core>, id: String, path: PathBuf) -> Result<(), String> {
    // A response saved earlier is no longer in memory, but its body is on disk.
    let kept = store::kept_body(&data_dir(&app)?, &id)?;
    if kept.exists() {
        return std::fs::write(&path, std::fs::read(&kept).map_err(|e| e.to_string())?).map_err(|e| e.to_string());
    }
    core.http.save_body(&id, &path).await
}
/// `body` asks for the complete body too, from memory.
#[tauri::command]
async fn keep_response(app: AppHandle, core: Shared<'_, Core>, id: String, response: serde_json::Value, body: bool) -> Result<(), String> {
    let dir = data_dir(&app)?;
    store::keep_response(&dir, &id, &response)?;
    if body {
        let path = store::kept_body(&dir, &id)?;
        if let Err(e) = core.http.save_body(&id, &path).await {
            let _ = store::drop_response(&dir, &id);
            return Err(e);
        }
    }
    Ok(())
}
#[tauri::command(async)]
fn kept_response(app: AppHandle, id: String) -> Result<serde_json::Value, String> {
    store::kept_response(&data_dir(&app)?, &id)
}
#[tauri::command(async)]
fn drop_response(app: AppHandle, id: String) -> Result<(), String> {
    store::drop_response(&data_dir(&app)?, &id)
}
#[tauri::command]
fn cancel(core: Shared<'_, Core>, id: String) {
    if let Some(token) = core.running.lock().unwrap().get(&id) {
        token.cancel();
    }
}
#[tauri::command]
fn clear_cookies(core: Shared<'_, Core>) {
    core.http.clear_cookies();
}
#[tauri::command]
fn list_cookies(core: Shared<'_, Core>) -> Vec<Cookie> {
    core.http.cookies()
}
#[tauri::command]
fn set_cookie(core: Shared<'_, Core>, old: Option<Cookie>, cookie: Cookie) -> Result<(), String> {
    core.http.set_cookie(old.as_ref(), &cookie)
}
#[tauri::command]
fn delete_cookie(core: Shared<'_, Core>, cookie: Cookie) {
    core.http.delete_cookie(&cookie);
}
/// Opens the browser, and answers once it has come back. `cancel` with the same id stops waiting.
#[tauri::command]
async fn sign_in(app: AppHandle, core: Shared<'_, Core>, id: String, oauth: OAuth2, vars: Vars, verify_tls: bool) -> Result<oauth::SignedIn, String> {
    let token = core.start(&id);
    let open = |page: &str| app.opener().open_url(page, None::<&str>).map_err(|e| format!("The browser could not be opened ({e})."));
    let result = core.http.sign_in(&oauth::substituted(&oauth, &vars), verify_tls, open, token).await;
    core.finish(&id);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_focus();
    }
    result
}
#[tauri::command]
fn signed_in(core: Shared<'_, Core>, oauth: OAuth2, vars: Vars) -> Option<oauth::SignedIn> {
    core.http.signed_in(&oauth::substituted(&oauth, &vars))
}
#[tauri::command(async)]
fn sign_out(core: Shared<'_, Core>, oauth: OAuth2, vars: Vars) {
    core.http.sign_out(&oauth::substituted(&oauth, &vars));
}
#[tauri::command]
async fn grpc_describe(core: Shared<'_, Core>, request: Request, vars: Vars) -> Result<Vec<GrpcService>, String> {
    let (request, identity) = core.http.for_grpc(&request, &vars).await?;
    grpc::describe(&request, &vars, identity).await
}
#[tauri::command]
async fn grpc_call(core: Shared<'_, Core>, id: String, request: Request, vars: Vars) -> Result<GrpcResponse, String> {
    let token = core.start(&id);
    let result = async {
        let ready = tokio::select! {
            ready = core.http.for_grpc(&request, &vars) => ready,
            _ = token.cancelled() => Err("Cancelled".into()),
        };
        let (request, identity) = ready?;
        grpc::call(&id, &request, &vars, identity, token.clone()).await
    }
    .await;
    core.finish(&id);
    result
}
/// Resolves when the connection ends; progress arrives as "stream" events.
#[tauri::command]
async fn ws_run(app: AppHandle, core: Shared<'_, Core>, id: String, request: Request, vars: Vars) -> Result<(), String> {
    let token = core.start(&id);
    let (tx, rx) = mpsc::unbounded_channel();
    core.sockets.lock().unwrap().insert(id.clone(), tx);
    let result = ws::run(&core.http, &id, &request, &vars, rx, token, sink(app)).await;
    core.sockets.lock().unwrap().remove(&id);
    core.finish(&id);
    result
}
#[tauri::command]
fn ws_send(core: Shared<'_, Core>, id: String, text: String) -> Result<(), String> {
    let sockets = core.sockets.lock().unwrap();
    sockets.get(&id).and_then(|tx| tx.send(text).ok()).ok_or("The connection is closed.".into())
}
#[tauri::command(async)]
fn codegen(request: Request, vars: Vars, lang: String) -> Result<String, String> {
    convert::codegen(&request, &vars, &lang)
}
#[tauri::command(async)]
fn import_text(text: String, name: Option<String>) -> Result<ImportResult, String> {
    convert::import(&text, name.as_deref())
}
#[tauri::command(async)]
fn import_file(path: PathBuf) -> Result<ImportResult, String> {
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    convert::import(&text, path.file_name().and_then(|n| n.to_str()))
}
#[tauri::command(async)]
fn export_collection(collection: Collection, path: PathBuf) -> Result<(), String> {
    std::fs::write(&path, convert::export_postman(&collection)).map_err(|e| e.to_string())
}
#[tauri::command(async)]
fn read_csv(path: PathBuf) -> Result<Vec<Vec<String>>, String> {
    engine::sheet::read_csv(&path)
}
/// Makes a folder for the collection inside `parent`, and keeps it there from now on.
#[tauri::command(async)]
fn folder_start(app: AppHandle, core: Shared<'_, Core>, collection: Collection, parent: PathBuf) -> Result<folder::Synced, String> {
    let _one_at_a_time = core.syncing.lock().unwrap();
    let dir = data_dir(&app)?;
    folder::start(&dir, &core.vault(&dir), &collection, &parent)
}
#[tauri::command(async)]
fn folder_open(app: AppHandle, core: Shared<'_, Core>, path: PathBuf, collections: Vec<Collection>) -> Result<folder::Synced, String> {
    let _one_at_a_time = core.syncing.lock().unwrap();
    let dir = data_dir(&app)?;
    folder::open(&dir, &core.vault(&dir), &path, &collections)
}
#[tauri::command(async)]
fn folder_sync(app: AppHandle, core: Shared<'_, Core>, collection: Collection) -> Result<folder::Synced, String> {
    let _one_at_a_time = core.syncing.lock().unwrap();
    let dir = data_dir(&app)?;
    folder::sync(&dir, &core.vault(&dir), &collection)
}
#[tauri::command(async)]
fn folder_stop(app: AppHandle, core: Shared<'_, Core>, id: String) -> Result<(), String> {
    let _one_at_a_time = core.syncing.lock().unwrap();
    folder::forget(&data_dir(&app)?, &id);
    Ok(())
}
#[tauri::command(async)]
fn folder_stamps(paths: Vec<PathBuf>) -> Vec<String> {
    paths.iter().map(|p| folder::stamp(p)).collect()
}
/// Shows a collection's main file in Finder.
#[tauri::command]
fn show_folder(app: AppHandle, path: PathBuf) -> Result<(), String> {
    app.opener().reveal_item_in_dir(path.join("yonder.yaml")).map_err(|e| format!("The folder could not be shown ({e})."))
}
#[tauri::command]
async fn check_update(app: AppHandle, core: Shared<'_, Core>) -> Result<UpdateInfo, String> {
    core.http.latest_release(&app.package_info().version.to_string()).await
}
/// Downloads and replaces the app while this copy keeps running. Only a file signed with the release key is accepted.
#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    let failed = |e: tauri_plugin_updater::Error| format!("The update could not be installed ({e}).");
    let update = app.updater().map_err(failed)?.check().await.map_err(failed)?;
    let update = update.ok_or("This release has no automatic update. Use View release in Settings.")?;
    update.download_and_install(|_, _| {}, || {}).await.map_err(failed)
}
/// The version on disk, when the app was replaced while running.
#[tauri::command(async)]
fn replaced(core: Shared<'_, Core>) -> Option<String> {
    core.installed.replaced()
}
/// Tauri's own restart opens the new copy behind other windows, and before this one has closed.
#[tauri::command]
fn restart(app: AppHandle, core: Shared<'_, Core>) {
    if let Some(bundle) = core.installed.bundle().filter(|_| cfg!(target_os = "macos")) {
        let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.1; done; if [ -n "$RUSTMAN_DATA_DIR" ]; then exec open -n --env "RUSTMAN_DATA_DIR=$RUSTMAN_DATA_DIR" "$2"; else exec open -n "$2"; fi"#;
        let null = std::process::Stdio::null;
        let next = std::process::Command::new("/bin/sh").args(["-c", script, "sh", &std::process::id().to_string()]).arg(bundle).stdin(null()).stdout(null()).stderr(null()).spawn();
        if next.is_ok() {
            return app.exit(0);
        }
    }
    app.restart();
}
/// Files this session wrote. Only these can be opened from the UI.
#[tauri::command(async)]
fn save_table(core: Shared<'_, Core>, path: PathBuf, sheet: Option<engine::sheet::Sheet>, csv: Option<String>) -> Result<usize, String> {
    let cut = match (sheet, csv) {
        (Some(sheet), _) => engine::sheet::save_xlsx(&sheet, &path)?,
        // Excel only reads a CSV file as UTF-8 when it starts with this mark.
        (None, Some(text)) => std::fs::write(&path, format!("\u{feff}{text}")).map(|_| 0).map_err(|e| e.to_string())?,
        _ => return Err("There is nothing to save.".into()),
    };
    core.saved.lock().unwrap().push(path);
    Ok(cut)
}
/// Layers was called Trellis, and Sheaf before that.
fn layers() -> Option<PathBuf> {
    ["/Applications/Layers.app", "/Applications/Trellis.app", "/Applications/Sheaf.app"].map(PathBuf::from).into_iter().find(|app| app.exists())
}
#[tauri::command]
fn sheet_app() -> Option<String> {
    layers()?.file_stem()?.to_str().map(String::from)
}
/// Opens in Layers when it is installed, or else in the usual app for the file.
#[tauri::command]
fn open_saved(app: AppHandle, core: Shared<'_, Core>, path: PathBuf) -> Result<(), String> {
    if !core.saved.lock().unwrap().contains(&path) {
        return Err("Only a file saved from Yonder can be opened.".into());
    }
    app.opener().open_path(path.to_string_lossy(), layers().map(|p| p.to_string_lossy().into_owned())).map_err(|e| e.to_string())
}
#[tauri::command]
fn set_icon(app: AppHandle, core: Shared<'_, Core>, icon: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let file = core.installed.bundle().map(PathBuf::from);
        app.run_on_main_thread(move || bundle::set_icon(icon == "dawn", file)).map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, core, icon);
    Ok(())
}
/// The UI calls this after it has saved, in answer to the "quit" event.
#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let item = |id: &str, text: &str, key: &str| MenuItem::with_id(app, id, text, true, Some(key));
    Menu::with_items(app, &[
        &Submenu::with_items(app, "Yonder", true, &[
            &PredefinedMenuItem::about(app, None, None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("settings", "Settings…", "Cmd+,")?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("quit", "Quit Yonder", "Cmd+Q")?,
        ])?,
        &Submenu::with_items(app, "File", true, &[
            &item("new-tab", "New Request", "Cmd+T")?,
            &item("close-tab", "Close Tab", "Cmd+W")?,
            &item("reopen-tab", "Reopen Closed Tab", "Cmd+Shift+T")?,
            &PredefinedMenuItem::separator(app)?,
            &item("save", "Save", "Cmd+S")?,
            &item("import", "Import…", "Cmd+O")?,
        ])?,
        &Submenu::with_items(app, "Edit", true, &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ])?,
        &Submenu::with_items(app, "View", true, &[
            &item("palette", "Command Palette", "Cmd+K")?,
            &MenuItem::with_id(app, "themes", "Themes…", true, None::<&str>)?,
            &item("sidebar", "Toggle Sidebar", "Cmd+\\")?,
            &item("layout", "Toggle Response Layout", "Cmd+Shift+L")?,
            &PredefinedMenuItem::separator(app)?,
            &item("next-tab", "Next Tab", "Ctrl+Tab")?,
            &item("prev-tab", "Previous Tab", "Ctrl+Shift+Tab")?,
            &PredefinedMenuItem::fullscreen(app, None)?,
        ])?,
        &Submenu::with_items(app, "Request", true, &[
            &item("send", "Send", "Cmd+Enter")?,
            &item("cancel", "Cancel", "Cmd+.")?,
            &item("focus-url", "Edit URL", "Cmd+L")?,
            &item("environments", "Environments…", "Cmd+E")?,
            &item("code", "Generate Code…", "Cmd+Shift+C")?,
        ])?,
    ])
}

pub fn run() {
    #[cfg(target_os = "macos")]
    bundle::take_new_name();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .manage(Core::new())
        .menu(menu)
        .on_menu_event(|app, event| {
            let _ = app.emit("menu", event.id().as_ref());
        })
        .on_window_event(|window, event| {
            // The UI saves first and then quits. A second try always closes, in case it cannot answer.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && !window.state::<Core>().closing.swap(true, Ordering::Relaxed)
            {
                api.prevent_close();
                let _ = window.emit("menu", "quit");
            }
        })
        .invoke_handler(tauri::generate_handler![
            load_state, save_state, http_send, save_response_body, keep_response, kept_response, drop_response, cancel, clear_cookies, grpc_describe, grpc_call,
            ws_run, ws_send, codegen, import_text, import_file, export_collection, check_update, install_update, replaced, restart, save_table, sheet_app, open_saved, set_icon, quit,
            unprotected, set_network, list_cookies, set_cookie, delete_cookie, sign_in, signed_in, sign_out, read_csv,
            folder_start, folder_open, folder_sync, folder_stop, folder_stamps, show_folder
        ])
        .run(tauri::generate_context!())
        .expect("could not start Yonder");
}
