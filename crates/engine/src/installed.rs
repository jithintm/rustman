//! Notices when the app on disk was replaced while this copy keeps running.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

type Id = (u64, u64, SystemTime);

pub struct Installed {
    exe: PathBuf,
    started: Option<Id>,
    seen: Mutex<Option<Id>>,
}
impl Installed {
    /// Call at launch, so `exe` still is the running program.
    pub fn new(exe: PathBuf) -> Self {
        Self { started: id(&exe), exe, seen: Mutex::default() }
    }
    /// The version now on disk when it is not the running one. A copy may still be in progress, so it has to look the same twice.
    pub fn replaced(&self) -> Option<String> {
        let now = id(&self.exe);
        let before = std::mem::replace(&mut *self.seen.lock().unwrap(), now);
        (self.started.is_some() && now.is_some() && now != self.started && now == before).then(|| version(&self.exe).unwrap_or_default())
    }
    /// The `.app` folder, when running from one.
    pub fn bundle(&self) -> Option<&Path> {
        self.exe.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app"))
    }
}
#[cfg(unix)]
fn id(path: &Path) -> Option<Id> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path).ok()?;
    Some((m.ino(), m.len(), m.modified().ok()?))
}
#[cfg(not(unix))]
fn id(path: &Path) -> Option<Id> {
    let m = std::fs::metadata(path).ok()?;
    Some((0, m.len(), m.modified().ok()?))
}
fn version(exe: &Path) -> Option<String> {
    let plist = std::fs::read_to_string(exe.ancestors().nth(2)?.join("Info.plist")).ok()?;
    let rest = plist.split_once("<key>CFBundleShortVersionString</key>")?.1;
    Some(rest.split_once("<string>")?.1.split_once("</string>")?.0.trim().to_string())
}
