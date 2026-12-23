//! The app's own file on disk: its name and its icon.
use std::path::{Path, PathBuf};
use std::process::Command;

/// The app was called Rustman, and an update keeps the file name it finds. Renames the file, then opens it again from there.
pub fn take_new_name() {
    let Some(old) = std::env::current_exe().ok().and_then(|exe| exe.ancestors().nth(3).map(Path::to_path_buf)) else { return };
    let new = old.with_file_name("Yonder.app");
    if old.file_name().is_none_or(|n| n != "Rustman.app") || new.exists() || std::fs::rename(&old, &new).is_err() {
        return;
    }
    let mut open = Command::new("/usr/bin/open");
    open.arg("-n");
    if let Some(dir) = std::env::var_os("RUSTMAN_DATA_DIR") {
        let mut pair = std::ffi::OsString::from("RUSTMAN_DATA_DIR=");
        pair.push(dir);
        open.arg("--env").arg(pair);
    }
    if open.arg(&new).status().is_ok_and(|s| s.success()) {
        std::process::exit(0);
    }
    let _ = std::fs::rename(&new, &old);
}

/// Shows an icon in the Dock now, and on the app's file so it stays after quitting. Night is the one the app is built with.
pub fn set_icon(dawn: bool, bundle: Option<PathBuf>) {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage, NSWorkspace, NSWorkspaceIconCreationOptions};
    use objc2_foundation::{NSData, NSString};
    let Some(main) = MainThreadMarker::new() else { return };
    let bytes: &[u8] = if dawn { include_bytes!("../icons/dawn.png") } else { include_bytes!("../icons/night.png") };
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes)) else { return };
    unsafe { NSApplication::sharedApplication(main).setApplicationIconImage(Some(&image)) };
    // An update brings a fresh file, so this is checked on every start.
    if let Some(bundle) = bundle.filter(|b| b.join("Icon\r").exists() != dawn) {
        let path = NSString::from_str(&bundle.to_string_lossy());
        NSWorkspace::sharedWorkspace().setIcon_forFile_options(dawn.then_some(&*image), &path, NSWorkspaceIconCreationOptions(0));
    }
}
