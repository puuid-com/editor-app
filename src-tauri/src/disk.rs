//! Files and folders on disk, for the File System Access API that `disk.js`
//! gives the page. The page only reaches what someone picked in a dialog, and
//! the default workspace once they accept it.

use std::{
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::UNIX_EPOCH,
};

use serde::Serialize;
use tauri::{
    AppHandle, Manager, State, WebviewWindow,
    ipc::{InvokeBody, Request, Response},
};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};

/// An error with the `DOMException` name a browser would give it.
#[derive(Debug, Serialize)]
pub struct DiskError {
    name: &'static str,
    message: String,
}

type Result<T> = std::result::Result<T, DiskError>;

fn fail<T>(name: &'static str, message: impl Into<String>) -> Result<T> {
    Err(DiskError {
        name,
        message: message.into(),
    })
}

impl From<io::Error> for DiskError {
    fn from(error: io::Error) -> Self {
        use io::ErrorKind::*;
        let name = match error.kind() {
            NotFound => "NotFoundError",
            PermissionDenied | ReadOnlyFilesystem => "NotAllowedError",
            NotADirectory | IsADirectory => "TypeMismatchError",
            StorageFull | QuotaExceeded => "QuotaExceededError",
            DirectoryNotEmpty | AlreadyExists => "InvalidModificationError",
            _ => "InvalidStateError",
        };
        Self {
            name,
            message: error.to_string(),
        }
    }
}

/// What the page may read and write, kept for the next time the app opens.
pub struct Granted {
    paths: Mutex<Vec<PathBuf>>,
    file: PathBuf,
}

impl Granted {
    pub fn load(app: &AppHandle) -> tauri::Result<Self> {
        let file = app.path().app_config_dir()?.join("granted.json");
        let paths = fs::read(&file)
            .ok()
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_default();
        Ok(Self {
            paths: Mutex::new(paths),
            file,
        })
    }

    fn has(&self, path: &Path) -> bool {
        // `..` would lead out of a folder that still starts the path.
        let plain = !path
            .components()
            .any(|part| matches!(part, Component::ParentDir));
        plain
            && self
                .paths
                .lock()
                .unwrap()
                .iter()
                .any(|granted| path.starts_with(granted))
    }

    fn add(&self, path: &Path) -> Result<()> {
        if self.has(path) {
            return Ok(());
        }
        let mut paths = self.paths.lock().unwrap();
        paths.retain(|granted| !granted.starts_with(path));
        paths.push(path.to_path_buf());
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder)?;
        }
        let json = serde_json::to_vec(&*paths).map_err(io::Error::from)?;
        Ok(fs::write(&self.file, json)?)
    }

    fn check(&self, path: &Path) -> Result<()> {
        if self.has(path) {
            return Ok(());
        }
        fail(
            "NotAllowedError",
            format!("{} was not opened in Editor", path.display()),
        )
    }
}

#[derive(Serialize)]
pub struct Entry {
    name: String,
    path: String,
    kind: &'static str,
}

impl Entry {
    /// None for a name or path that isn't Unicode, which the page can't hold.
    fn new(path: &Path, folder: bool) -> Option<Self> {
        let name = path.file_name().unwrap_or(path.as_os_str());
        Some(Self {
            name: name.to_str()?.to_owned(),
            path: path.to_str()?.to_owned(),
            kind: if folder { "directory" } else { "file" },
        })
    }
}

fn grant(granted: &Granted, path: &Path, folder: bool) -> Result<Entry> {
    let Some(entry) = Entry::new(path, folder) else {
        return fail(
            "InvalidStateError",
            format!("{} has a name Editor can't read", path.display()),
        );
    };
    granted.add(path)?;
    Ok(entry)
}

/// A dialog that starts in `start`, or next to it when it is a file.
fn dialog(window: &WebviewWindow, start: Option<PathBuf>) -> FileDialogBuilder<tauri::Wry> {
    let dialog = window
        .dialog()
        .file()
        .set_parent(window)
        .set_can_create_directories(true);
    let folder = start.and_then(|path| {
        if path.is_dir() {
            Some(path)
        } else {
            path.parent().map(Path::to_path_buf)
        }
    });
    match folder {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    }
}

/// A test has nobody to answer a dialog: it picks EDITOR_APP_PROBE_PICK.
fn picked_by_probe() -> Option<PathBuf> {
    #[cfg(feature = "probe")]
    return std::env::var_os("EDITOR_APP_PROBE_PICK").map(PathBuf::from);
    #[cfg(not(feature = "probe"))]
    None
}

fn picked(path: Option<FilePath>) -> Option<PathBuf> {
    path.and_then(|path| path.into_path().ok())
}

#[tauri::command(async)]
pub fn disk_pick_files(
    window: WebviewWindow,
    granted: State<Granted>,
    start: Option<PathBuf>,
    multiple: bool,
) -> Result<Vec<Entry>> {
    let paths: Vec<PathBuf> = if let Some(path) = picked_by_probe() {
        vec![path]
    } else if multiple {
        dialog(&window, start)
            .blocking_pick_files()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| path.into_path().ok())
            .collect()
    } else {
        picked(dialog(&window, start).blocking_pick_file())
            .into_iter()
            .collect()
    };
    paths
        .iter()
        .map(|path| grant(&granted, path, false))
        .collect()
}

#[tauri::command(async)]
pub fn disk_pick_folder(
    window: WebviewWindow,
    granted: State<Granted>,
    start: Option<PathBuf>,
) -> Result<Option<Entry>> {
    picked_by_probe()
        .or_else(|| picked(dialog(&window, start).blocking_pick_folder()))
        .map(|path| grant(&granted, &path, true))
        .transpose()
}

/// Like browsers, leaves an empty file there when none exists yet.
#[tauri::command(async)]
pub fn disk_pick_save(
    window: WebviewWindow,
    granted: State<Granted>,
    start: Option<PathBuf>,
    name: String,
) -> Result<Option<Entry>> {
    let path = picked_by_probe().or_else(|| {
        picked(
            dialog(&window, start)
                .set_file_name(name)
                .blocking_save_file(),
        )
    });
    let Some(path) = path else {
        return Ok(None);
    };
    let entry = grant(&granted, &path, false)?;
    create_file(&path)?;
    Ok(Some(entry))
}

fn default_workspace(app: &AppHandle) -> Result<PathBuf> {
    match app.path().home_dir() {
        Ok(home) => Ok(home.join("Editor")),
        Err(error) => fail("NotFoundError", error.to_string()),
    }
}

/// The folder suggested for someone's files. The home folder rather than
/// Documents, which macOS asks about again after each unsigned update, and
/// which iCloud and OneDrive move.
#[tauri::command(async)]
pub fn disk_default_workspace(app: AppHandle) -> Result<String> {
    Ok(default_workspace(&app)?.display().to_string())
}

#[tauri::command(async)]
pub fn disk_create_default_workspace(app: AppHandle, granted: State<Granted>) -> Result<Entry> {
    let path = default_workspace(&app)?;
    fs::create_dir_all(&path)?;
    grant(&granted, &path, true)
}

#[tauri::command(async)]
pub fn disk_granted(granted: State<Granted>, path: PathBuf) -> bool {
    granted.has(&path)
}

#[tauri::command(async)]
pub fn disk_list(granted: State<Granted>, path: PathBuf) -> Result<Vec<Entry>> {
    granted.check(&path)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(&path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        // Links to files show. Links to folders don't, as in Chromium: one to
        // a folder above it would never end.
        if kind.is_symlink() && !path.is_file() {
            continue;
        }
        entries.extend(Entry::new(&path, kind.is_dir()));
    }
    Ok(entries)
}

fn child(parent: &Path, name: &str) -> Result<PathBuf> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(only)), None) if only == OsStr::new(name) => Ok(parent.join(name)),
        _ => fail("TypeError", format!("“{name}” can't be a file name")),
    }
}

fn create_file(path: &Path) -> io::Result<()> {
    match fs::File::create_new(path) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}

/// The file or folder `name` in `parent`, created first if asked to.
#[tauri::command(async)]
pub fn disk_child(
    granted: State<Granted>,
    parent: PathBuf,
    name: String,
    folder: bool,
    create: bool,
) -> Result<String> {
    let path = child(&parent, &name)?;
    granted.check(&path)?;
    if create && !path.exists() {
        if folder {
            fs::create_dir(&path)?;
        } else {
            create_file(&path)?;
        }
    }
    if fs::metadata(&path)?.is_dir() != folder {
        return fail("TypeMismatchError", format!("{name} is of another kind"));
    }
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command(async)]
pub fn disk_remove(granted: State<Granted>, path: PathBuf, recursive: bool) -> Result<()> {
    granted.check(&path)?;
    // The link itself, not what it leads to.
    if !fs::symlink_metadata(&path)?.is_dir() {
        fs::remove_file(&path)?;
    } else if recursive {
        fs::remove_dir_all(&path)?;
    } else {
        fs::remove_dir(&path)?;
    }
    Ok(())
}

fn same(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[tauri::command(async)]
pub fn disk_same(granted: State<Granted>, a: PathBuf, b: PathBuf) -> bool {
    granted.has(&a) && granted.has(&b) && same(&a, &b)
}

/// The names that lead from `folder` to `path`, or None outside it. A dialog
/// can give another path to the same place, such as one through a link.
fn names_between(folder: &Path, path: &Path) -> Option<Vec<String>> {
    let names = |folder: &Path, path: &Path| -> Option<Vec<String>> {
        let rest = path.strip_prefix(folder).ok()?;
        rest.iter()
            .map(|name| name.to_str().map(str::to_owned))
            .collect()
    };
    names(folder, path).or_else(|| {
        // The file itself may be a link to anywhere.
        let parent = path.parent()?.canonicalize().ok()?;
        names(
            &folder.canonicalize().ok()?,
            &parent.join(path.file_name()?),
        )
    })
}

#[tauri::command(async)]
pub fn disk_resolve(
    granted: State<Granted>,
    folder: PathBuf,
    path: PathBuf,
) -> Option<Vec<String>> {
    (granted.has(&folder) && granted.has(&path))
        .then(|| names_between(&folder, &path))
        .flatten()
}

#[tauri::command(async)]
pub fn disk_rename(granted: State<Granted>, path: PathBuf, name: String) -> Result<String> {
    let target = child(path.parent().unwrap_or(&path), &name)?;
    granted.check(&path)?;
    granted.check(&target)?;
    // Most disks take `a.txt` and `A.txt` for one file, which can change case.
    if target.exists() && !same(&path, &target) {
        return fail("InvalidModificationError", format!("{name} already exists"));
    }
    fs::rename(&path, &target)?;
    Ok(target.to_string_lossy().into_owned())
}

/// When the file was last modified, as eight bytes, then what it holds.
#[tauri::command(async)]
pub fn disk_read(granted: State<Granted>, path: PathBuf) -> Result<Response> {
    granted.check(&path)?;
    // Read first, so a change made meanwhile shows as one the next time.
    let modified = fs::metadata(&path)?.modified()?;
    let modified = modified
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |time| time.as_millis() as f64);
    let mut bytes = modified.to_le_bytes().to_vec();
    bytes.extend(fs::read(&path)?);
    Ok(Response::new(bytes))
}

/// Replaces the file named in the `path` header with the request's body.
#[tauri::command(async)]
pub fn disk_write(granted: State<Granted>, request: Request<'_>) -> Result<()> {
    let InvokeBody::Raw(data) = request.body() else {
        return fail("TypeError", "Expected the file's bytes");
    };
    let path = request
        .headers()
        .get("path")
        .map(|path| percent_encoding::percent_decode(path.as_bytes()).decode_utf8_lossy());
    let Some(path) = path.as_deref().map(Path::new) else {
        return fail("TypeError", "Expected the file's path");
    };
    granted.check(path)?;
    Ok(replace(path, data)?)
}

/// Writes a copy next to the file, then swaps them, so that a full disk or a
/// crash leaves the old file whole. The copy keeps its permissions and tags.
fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    static COPIES: AtomicU32 = AtomicU32::new(0);

    // What a link leads to, so that it stays a link.
    let path = &path.canonicalize()?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let copy = path.with_file_name(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        COPIES.fetch_add(1, Ordering::Relaxed)
    ));
    // Read-only files stay as they are; swapping would get around that.
    fs::OpenOptions::new().write(true).open(path)?;
    let swapped = fs::copy(path, &copy)
        .and_then(|_| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&copy)?;
            io::Write::write_all(&mut file, data)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&copy, path));
    let Err(error) = swapped else {
        return Ok(());
    };
    let _ = fs::remove_file(&copy);
    match error.kind() {
        // The folder takes no new files, or another app holds this one open.
        io::ErrorKind::PermissionDenied => fs::write(path, data),
        _ => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("editor-app-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn reaches_only_what_was_granted() {
        let folder = folder("granted");
        let granted = Granted {
            paths: Mutex::default(),
            file: folder.join("config/granted.json"),
        };
        let open = folder.join("open");
        granted.add(&open).unwrap();
        assert!(granted.has(&open.join("a/b.txt")));
        assert!(!granted.has(&folder.join("open-not")));
        assert!(!granted.has(&folder));
        assert!(!granted.has(&open.join("../secret.txt")));
        let stored: Vec<PathBuf> =
            serde_json::from_slice(&fs::read(&granted.file).unwrap()).unwrap();
        assert_eq!(stored, [open]);
    }

    #[test]
    fn takes_one_name_at_a_time() {
        let folder = Path::new("folder");
        assert_eq!(child(folder, "a.txt").unwrap(), folder.join("a.txt"));
        for name in ["", ".", "..", "a/b", "/a", "a/"] {
            assert!(child(folder, name).is_err(), "{name}");
        }
    }

    #[test]
    fn replaces_a_file_and_leaves_nothing_behind() {
        let folder = folder("replace");
        let file = folder.join("a.txt");
        fs::write(&file, "a longer text").unwrap();
        replace(&file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn finds_a_file_in_a_folder_through_a_link() {
        let folder = folder("resolve");
        let real = folder.join("real");
        let link = folder.join("link");
        fs::create_dir_all(real.join("notes")).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let file = real.join("notes/a.txt");
        let names = Some(vec!["notes".to_owned(), "a.txt".to_owned()]);
        assert_eq!(names_between(&real, &file), names);
        assert_eq!(names_between(&link, &file), names);
        assert_eq!(names_between(&real.join("notes"), &folder), None);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_links_and_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let folder = folder("links");
        let file = folder.join("script.sh");
        let link = folder.join("link.sh");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        symlink(&file, &link).unwrap();
        replace(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o755
        );

        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(replace(&file, b"newer").is_err());
        assert_eq!(fs::read(&file).unwrap(), b"new");
    }
}
