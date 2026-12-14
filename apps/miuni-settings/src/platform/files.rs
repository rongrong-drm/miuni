//! Filesystem helpers: atomic configuration writes and XDG "open" actions.

use std::fs;
use std::io::Write;
use std::path::Path;

use gettextrs::gettext;
use gio::prelude::*;

/// Write `contents` to `path` atomically: same-directory temporary file, fsync,
/// rename. The temporary file is removed if the operation is cancelled.
pub fn write_atomic(
    path: &Path,
    contents: &str,
    cancellable: &gio::Cancellable,
) -> Result<(), String> {
    if cancellable.is_cancelled() {
        return Err(gettext("已取消"));
    }
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.toml".to_owned());
    let temporary = directory.join(format!(".{file_name}.tmp-{}", std::process::id()));

    let result = (|| {
        let mut file = fs::File::create(&temporary)
            .map_err(|error| format!("{}: {error}", temporary.display()))?;
        file.write_all(contents.as_bytes())
            .map_err(|error| format!("{}: {error}", temporary.display()))?;
        file.sync_all()
            .map_err(|error| format!("{}: {error}", temporary.display()))?;
        if cancellable.is_cancelled() {
            return Err(gettext("已取消"));
        }
        fs::rename(&temporary, path).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Open a folder in the desktop's file manager. Goes through `GAppInfo`, which
/// uses the portal when the session provides one; no X11 assumptions.
pub fn open_folder(path: &Path) -> Result<(), String> {
    let uri = gio::File::for_path(path).uri();
    gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
        .map_err(|error| error.to_string())
}

/// Open a file with the user's default handler.
pub fn open_file(path: &Path) -> Result<(), String> {
    open_folder(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_atomically_and_replaces() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        let cancellable = gio::Cancellable::new();
        write_atomic(&path, "a = 1\n", &cancellable).expect("write");
        assert_eq!(fs::read_to_string(&path).unwrap(), "a = 1\n");
        write_atomic(&path, "a = 2\n", &cancellable).expect("rewrite");
        assert_eq!(fs::read_to_string(&path).unwrap(), "a = 2\n");
    }

    #[test]
    fn cancelled_writes_leave_no_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        let cancellable = gio::Cancellable::new();
        cancellable.cancel();
        assert!(write_atomic(&path, "a = 1\n", &cancellable).is_err());
        assert!(!path.exists());
    }
}
