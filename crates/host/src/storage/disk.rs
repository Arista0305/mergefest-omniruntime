use std::fs::{self, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use super::{Entries, MAX_APP_BYTES, StorageError, check_key};

const DATA_FILE: &str = "storage.json";
// Each byte takes at most four characters plus the entry's brackets and commas.
// Every entry has at least one key byte, so the quota also bounds this overhead.
const MAX_FILE_BYTES: usize = 12 * MAX_APP_BYTES + 2;

#[derive(Debug)]
pub(super) struct DiskApp {
    dir: PathBuf,
    pub(super) entries: Entries,
    // Keep the lock file in place so concurrent opens always lock the same file.
    _lock: File,
}

impl DiskApp {
    pub(super) fn open(root: &Path, app: &str) -> Result<Self, StorageError> {
        check_app_name(app)?;
        fs::create_dir_all(root).map_err(|err| disk_error(root, err))?;
        let app_dir = root.join(app);
        create_directory(&app_dir)?;
        let dir = app_dir.join("shared");
        create_directory(&dir)?;

        let lock_path = dir.join("storage.lock");
        file_exists(&lock_path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|err| disk_error(&lock_path, err))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StorageError::InUse(app.to_owned())),
            Err(TryLockError::Error(err)) => return Err(disk_error(&lock_path, err)),
        }

        let entries = load(&dir.join(DATA_FILE))?;
        Ok(Self {
            dir,
            entries,
            _lock: lock,
        })
    }

    pub(super) fn save(&mut self, entries: Entries) -> Result<(), StorageError> {
        let path = self.dir.join(DATA_FILE);
        let mut temp =
            tempfile::NamedTempFile::new_in(&self.dir).map_err(|err| disk_error(&path, err))?;
        let pairs: Vec<_> = entries.iter().collect();
        {
            let mut writer = BufWriter::new(temp.as_file_mut());
            serde_json::to_writer(&mut writer, &pairs).map_err(|err| disk_error(&path, err))?;
            writer.flush().map_err(|err| disk_error(&path, err))?;
        }
        temp.as_file()
            .sync_all()
            .map_err(|err| disk_error(&path, err))?;
        // Leave the previous snapshot in place until the new one is complete.
        temp.persist(&path)
            .map_err(|err| disk_error(&path, err.error))?;
        self.entries = entries;
        Ok(())
    }
}

fn load(path: &Path) -> Result<Entries, StorageError> {
    if !file_exists(path)? {
        return Ok(Entries::new());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|err| disk_error(path, err))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(disk_error(path, "the storage file exceeds the size limit"));
    }
    let pairs: Vec<(Vec<u8>, Vec<u8>)> =
        serde_json::from_slice(&bytes).map_err(|err| disk_error(path, err))?;
    let mut entries = Entries::new();
    let mut used = 0;
    for (key, value) in pairs {
        check_key(&key).map_err(|err| disk_error(path, err))?;
        used += key.len() + value.len();
        if used > MAX_APP_BYTES {
            return Err(disk_error(path, StorageError::QuotaExceeded));
        }
        if entries.insert(key, value).is_some() {
            return Err(disk_error(
                path,
                "the storage file contains a duplicate key",
            ));
        }
    }
    Ok(entries)
}

fn check_app_name(app: &str) -> Result<(), StorageError> {
    omnirt_manifest::check_name(app).map_err(StorageError::InvalidAppName)?;
    #[cfg(windows)]
    if matches!(app, "con" | "prn" | "aux" | "nul")
        || (app.len() == 4
            && (app.starts_with("com") || app.starts_with("lpt"))
            && app.as_bytes()[3].is_ascii_digit())
    {
        return Err(StorageError::InvalidAppName(format!(
            "`{app}` is a reserved Windows name; choose a different app name"
        )));
    }
    Ok(())
}

fn create_directory(path: &Path) -> Result<(), StorageError> {
    match fs::create_dir(path) {
        Ok(()) => return Ok(()),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(disk_error(path, err)),
    }
    let meta = fs::symlink_metadata(path).map_err(|err| disk_error(path, err))?;
    if !meta.is_dir() || is_link(&meta) {
        return Err(disk_error(path, "expected a directory without links"));
    }
    Ok(())
}

fn file_exists(path: &Path) -> Result<bool, StorageError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !is_link(&meta) => Ok(true),
        Ok(_) => Err(disk_error(path, "expected a regular file without links")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(disk_error(path, err)),
    }
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

fn disk_error(path: &Path, err: impl std::fmt::Display) -> StorageError {
    StorageError::Disk(format!("couldn't use storage at {}: {err}", path.display()))
}
