mod database;
mod keychain;
#[cfg(debug_assertions)]
pub(crate) use keychain::check as check_keychain;

use crate::{clip::Clip, history::Snapshot, settings::Save};
use aes_gcm::Aes256Gcm;
use database::Database;
use dispatch2::{DispatchQueue, DispatchRetained};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub enum Change {
    Edited,
    Cleared,
    ModeChanged,
    Quit,
}

enum Write {
    Forget,
    Store(Snapshot),
}

trait Keys: Send {
    fn read(&self, account: &str) -> io::Result<Option<Aes256Gcm>>;
    fn create(&self, account: &str) -> io::Result<Aes256Gcm>;
    fn remove(&self, account: &str);
}

struct Writer {
    path: PathBuf,
    database: Option<Database>,
    keys: Box<dyn Keys>,
}

fn erase(path: &Path) -> io::Result<()> {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(error);
    }
    erase_sidecars(path)
}

fn erase_sidecars(path: &Path) -> io::Result<()> {
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        if let Err(error) = fs::remove_file(name)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
    }
    Ok(())
}

impl Writer {
    fn load(&mut self, limit: usize) -> io::Result<Snapshot> {
        let (db, entries) = Database::load(&self.path, &*self.keys, limit)?;
        self.database = Some(db);
        Ok(entries)
    }

    fn write(&mut self, request: Write) -> io::Result<()> {
        match request {
            Write::Forget => match self.database.take() {
                Some(db) => db.forget(&self.path, &*self.keys),
                None => erase(&self.path),
            },
            Write::Store(entries) => {
                let db = if let Some(db) = &mut self.database {
                    db
                } else {
                    // Never overwrite an existing file after a transient startup failure.
                    if self.path.try_exists()? {
                        return Ok(());
                    }
                    self.database
                        .insert(Database::fresh(&self.path, &*self.keys)?)
                };
                db.save(&entries)
            }
        }
    }
}

/// A serial GCD queue preserves the order of edits without keeping an idle
/// thread. A snapshot only clones Arc handles, even for multi-megabyte images.
pub struct Storage {
    queue: DispatchRetained<DispatchQueue>,
    writer: Arc<Mutex<Writer>>,
}

impl Storage {
    pub fn start(path: PathBuf, mode: Save, limit: usize) -> (Self, Snapshot) {
        Self::with_keys(path, mode, limit, keychain::Keychain(crate::BUNDLE_ID))
    }

    fn with_keys(
        path: PathBuf,
        mode: Save,
        limit: usize,
        keys: impl Keys + 'static,
    ) -> (Self, Snapshot) {
        let mut writer = Writer {
            path,
            database: None,
            keys: Box::new(keys),
        };
        let result = if mode == Save::Never {
            writer.write(Write::Forget).map(|()| Vec::new())
        } else {
            writer.load(limit)
        };
        let entries = result.unwrap_or_else(|error| {
            eprintln!("Encrypted history unavailable. Keeping this session in memory: {error}");
            Vec::new()
        });
        let queue = DispatchQueue::new("io.github.ivan-mezentsev.clipboard-keeper.storage", None);
        (
            Self {
                queue,
                writer: Arc::new(Mutex::new(writer)),
            },
            entries,
        )
    }

    pub fn update(&self, mode: Save, change: Change, entries: &[Arc<Clip>]) {
        use Change::*;
        let request = match (mode, change) {
            (_, Cleared) | (Save::Never, ModeChanged | Quit) => Write::Forget,
            (Save::AfterEachClip, Edited | ModeChanged | Quit) | (Save::OnExit, Quit) => {
                Write::Store(entries.to_vec())
            }
            _ => return,
        };
        let writer = self.writer.clone();
        self.queue.exec_async(move || {
            if let Err(error) = writer.lock().expect("serial writer").write(request) {
                eprintln!("Could not save history: {error}");
            }
        });
    }

    pub fn finish(self) {
        // Drain even if the last operation was an asynchronous clear.
        self.queue.exec_sync(|| {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes_gcm::KeyInit;
    use std::collections::HashMap;

    #[derive(Clone, Default)]
    pub(super) struct TestKeys {
        pub values: Arc<Mutex<HashMap<String, [u8; 32]>>>,
        pub locked: bool,
        pub fail_creation: bool,
    }

    impl Keys for TestKeys {
        fn read(&self, account: &str) -> io::Result<Option<Aes256Gcm>> {
            if self.locked {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(self
                .values
                .lock()
                .unwrap()
                .get(account)
                .map(|bytes| Aes256Gcm::new(bytes.into())))
        }
        fn create(&self, account: &str) -> io::Result<Aes256Gcm> {
            if self.locked || self.fail_creation {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let mut bytes = [0; 32];
            getrandom::fill(&mut bytes).unwrap();
            assert!(
                self.values
                    .lock()
                    .unwrap()
                    .insert(account.to_owned(), bytes)
                    .is_none()
            );
            Ok(Aes256Gcm::new(&bytes.into()))
        }
        fn remove(&self, account: &str) {
            self.values.lock().unwrap().remove(account);
        }
    }

    #[test]
    fn never_needs_no_key_and_leaves_no_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        fs::write(&path, b"old").unwrap();
        let (store, entries) = Storage::with_keys(
            path.clone(),
            Save::Never,
            40,
            TestKeys {
                locked: true,
                ..TestKeys::default()
            },
        );
        assert!(entries.is_empty());
        assert!(!path.exists());
        let data = [Arc::new(Clip::sample("in memory"))];
        store.update(Save::Never, Change::Edited, &data);
        store.update(Save::Never, Change::Quit, &data);
        store.finish();
        assert!(!path.exists());
    }

    #[test]
    fn save_modes_clear_and_locked_keychain() {
        use Change::*;
        use Save::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        let keys = TestKeys::default();
        let load = || Storage::with_keys(path.clone(), OnExit, 40, keys.clone());
        let (storage, _) = load();
        let data = [
            Arc::new(Clip::sample("first")),
            Arc::new(Clip::sample("last")),
        ];
        storage.update(OnExit, Edited, &data);
        storage.finish();
        let (storage, initial) = load();
        assert!(initial.is_empty());
        storage.update(OnExit, Quit, &data);
        storage.finish();
        let (storage, _) = Storage::with_keys(
            path.clone(),
            OnExit,
            40,
            TestKeys {
                locked: true,
                ..keys.clone()
            },
        );
        storage.update(OnExit, Quit, &[]);
        storage.finish();
        let (storage, loaded) = load();
        assert_eq!(loaded[1].preview(2_000).unwrap(), "last");
        storage.update(AfterEachClip, ModeChanged, &loaded);
        storage.update(AfterEachClip, Edited, &loaded[1..]);
        storage.finish();
        let (storage, loaded) = load();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].preview(2_000).unwrap(), "last");
        storage.update(OnExit, Cleared, &[]);
        storage.finish();
        assert!(!path.exists());
        let (storage, _) = load();
        storage.update(AfterEachClip, Edited, &data);
        storage.update(Never, ModeChanged, &data);
        storage.finish();
        assert!(!path.exists());
    }

    #[test]
    fn unusable_database_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        fs::write(&path, b"not a database").unwrap();
        let keys = TestKeys::default();
        let (storage, restored) =
            Storage::with_keys(path.clone(), Save::AfterEachClip, 40, keys.clone());
        assert!(restored.is_empty());
        storage.update(
            Save::AfterEachClip,
            Change::Edited,
            &[Arc::new(Clip::sample("new"))],
        );
        storage.finish();
        let (storage, restored) = Storage::with_keys(path, Save::OnExit, 40, keys);
        assert_eq!(restored[0].preview(2_000).unwrap(), "new");
        storage.finish();
    }
}
