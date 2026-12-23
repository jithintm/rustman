use engine::installed::Installed;
use std::{fs, path::Path};

fn app(root: &Path, name: &str, version: &str, body: &str) -> std::path::PathBuf {
    let app = root.join(name);
    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    fs::write(app.join("Contents/Info.plist"), format!("<dict><key>CFBundleShortVersionString</key>\n<string>{version}</string></dict>")).unwrap();
    fs::write(app.join("Contents/MacOS/rustman"), body).unwrap();
    app
}
#[test]
fn a_swapped_app_is_noticed_once_it_is_settled() {
    let root = std::env::temp_dir().join(format!("rustman-installed-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let now = app(&root, "Rustman.app", "0.2.0", "old");
    let me = Installed::new(now.join("Contents/MacOS/rustman"));
    assert_eq!(me.bundle(), Some(now.as_path()));
    assert_eq!((me.replaced(), me.replaced()), (None, None));

    let next = app(&root, "next.app", "0.2.1", "newer");
    fs::rename(&now, root.join("old.app")).unwrap();
    assert_eq!(me.replaced(), None, "missing for a moment during the swap");
    fs::rename(&next, &now).unwrap();
    assert_eq!(me.replaced(), None, "seen only once so far");
    assert_eq!(me.replaced().as_deref(), Some("0.2.1"));
    fs::remove_dir_all(&root).unwrap();
}
