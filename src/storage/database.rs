//! SQLite only sees sealed records. The encrypted index binds item identities to their
//! order. Reordering or appending one clip never re-encrypts the rest of the history.

use super::Keys;
use crate::{clip::Clip, history::Snapshot};
use aes_gcm::{Aes256Gcm, aead::AeadInOut};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{Arc, Weak},
};

type Id = [u8; 12];
const INDEX: &[u8] = b"clipboard-keeper/index/v1";
const RECORD: &[u8] = b"clipboard-keeper/clip/v1";

pub struct Database {
    connection: Connection,
    pub(super) account: String,
    cipher: Aes256Gcm,
    rows: Vec<(Weak<Clip>, Id)>,
}

fn seal(cipher: &Aes256Gcm, purpose: &[u8], value: &impl Serialize) -> io::Result<(Id, Vec<u8>)> {
    let mut bytes = postcard::to_stdvec(value).map_err(io::Error::other)?;
    let mut nonce = [0; 12];
    getrandom::fill(&mut nonce).map_err(io::Error::other)?;
    cipher
        .encrypt_in_place((&nonce).into(), purpose, &mut bytes)
        .map_err(|_| io::Error::other("could not encrypt snapshot"))?;
    Ok((nonce, bytes))
}

fn open<T: DeserializeOwned>(
    cipher: &Aes256Gcm,
    purpose: &[u8],
    nonce: &Id,
    mut bytes: Vec<u8>,
) -> Option<T> {
    cipher
        .decrypt_in_place(nonce.into(), purpose, &mut bytes)
        .ok()?;
    postcard::from_bytes(&bytes).ok()
}

fn save_index(connection: &Connection, cipher: &Aes256Gcm, ids: &[Id]) -> io::Result<()> {
    let (nonce, data) = seal(cipher, INDEX, &ids)?;
    connection
        .execute(
            "INSERT OR REPLACE INTO history VALUES (1, ?1, ?2)",
            params![nonce, data],
        )
        .map_err(io::Error::other)?;
    Ok(())
}

fn validated<T>(result: rusqlite::Result<Option<T>>) -> io::Result<Option<T>> {
    use rusqlite::{Error, ErrorCode};
    match result {
        Ok(value) => Ok(value),
        Err(Error::InvalidColumnType(..) | Error::FromSqlConversionFailure(..)) => Ok(None),
        Err(e)
            if matches!(
                e.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(io::Error::other(e)),
    }
}

impl Database {
    pub(super) fn load(path: &Path, keys: &dyn Keys, limit: usize) -> io::Result<(Self, Snapshot)> {
        if path.try_exists()?
            && let Some((connection, account)) = validated(Self::existing(path))?
            && let Some(cipher) = keys.read(&account)?
        {
            let mut db = Self {
                connection,
                account,
                cipher,
                rows: Vec::new(),
            };
            if let Some(entries) = validated(db.read(limit))? {
                return Ok((db, entries));
            }
            let previous = db.account;
            drop(db.connection);
            let fresh = Self::fresh(path, keys)?;
            keys.remove(&previous);
            return Ok((fresh, Vec::new()));
        }
        Ok((Self::fresh(path, keys)?, Vec::new()))
    }

    fn existing(path: &Path) -> rusqlite::Result<Option<(Connection, String)>> {
        let connection = Connection::open(path)?;
        for table in [c"history", c"clips"] {
            if !connection.table_exists(None, table)? {
                return Ok(None);
            }
        }
        let account = if connection.table_exists(None, c"keychain")? {
            connection
                .query_row("SELECT account FROM keychain WHERE id = 1", [], |row| {
                    row.get(0)
                })
                .optional()?
        } else {
            Some("history-v1".to_owned())
        };
        Ok(account.map(|name| (connection, name)))
    }

    /// Publish a fully initialized, empty SQLite file only after the new key
    /// has passed a non-interactive read back from Keychain.
    pub(super) fn fresh(path: &Path, keys: &dyn Keys) -> io::Result<Self> {
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let file = tempfile::NamedTempFile::new_in(parent)?;
        let account = format!(
            "history-{:016x}",
            getrandom::u64().map_err(io::Error::other)?
        );
        let cipher = keys.create(&account)?;
        let publish = || -> io::Result<()> {
            let db = Connection::open(file.path()).map_err(io::Error::other)?;
            db.execute_batch("
                PRAGMA auto_vacuum = FULL;
                BEGIN;
                CREATE TABLE keychain (id INTEGER PRIMARY KEY CHECK(id=1), account TEXT NOT NULL);
                CREATE TABLE clips (nonce BLOB PRIMARY KEY, data BLOB NOT NULL) WITHOUT ROWID;
                CREATE TABLE history (id INTEGER PRIMARY KEY CHECK(id=1), nonce BLOB NOT NULL, data BLOB NOT NULL);
            ").map_err(io::Error::other)?;
            db.execute("INSERT INTO keychain VALUES (1, ?1)", [&account])
                .map_err(io::Error::other)?;
            save_index(&db, &cipher, &[])?;
            db.execute_batch("COMMIT").map_err(io::Error::other)?;
            drop(db);
            super::erase_sidecars(path)?;
            file.persist(path)?;
            Ok(())
        };
        if let Err(error) = publish() {
            keys.remove(&account);
            return Err(error);
        }
        Ok(Self {
            connection: Connection::open(path).map_err(io::Error::other)?,
            account,
            cipher,
            rows: Vec::new(),
        })
    }

    pub(super) fn forget(self, path: &Path, keys: &dyn Keys) -> io::Result<()> {
        drop(self.connection);
        super::erase(path)?;
        keys.remove(&self.account);
        Ok(())
    }

    fn read(&mut self, limit: usize) -> rusqlite::Result<Option<Snapshot>> {
        let header: Option<(Vec<u8>, Vec<u8>)> = self
            .connection
            .query_row("SELECT nonce, data FROM history WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let Some((nonce, data)) = header else {
            return Ok(None);
        };
        let Ok(id) = nonce.try_into() else {
            return Ok(None);
        };
        let Some(ids) = open::<Vec<Id>>(&self.cipher, INDEX, &id, data) else {
            return Ok(None);
        };
        let mut entries = Vec::with_capacity(ids.len().min(limit));
        let mut query = self
            .connection
            .prepare("SELECT data FROM clips WHERE nonce = ?1")?;
        for id in ids {
            if entries.len() == limit {
                self.rows.push((Weak::new(), id));
                continue;
            }
            let Some(data) = query.query_row([id], |row| row.get(0)).optional()? else {
                return Ok(None);
            };
            let Some(clip) = open::<Clip>(&self.cipher, RECORD, &id, data) else {
                return Ok(None);
            };
            let clip = Arc::new(clip);
            self.rows.push((Arc::downgrade(&clip), id));
            entries.push(clip);
        }
        Ok(Some(entries))
    }

    pub fn save(&mut self, entries: &[Arc<Clip>]) -> io::Result<()> {
        if self.rows.len() == entries.len()
            && self
                .rows
                .iter()
                .zip(entries)
                .all(|((row, _), entry)| std::ptr::eq(row.as_ptr(), Arc::as_ptr(entry)))
        {
            return Ok(());
        }
        // Resolve surviving rows in one pass, even for a manually entered
        // limit of several thousand clips. Weak keeps addresses unique until
        // the transaction commits without retaining discarded payloads.
        let mut keep: HashMap<_, _> = entries
            .iter()
            .map(|clip| (Arc::as_ptr(clip), None))
            .collect();
        let mut rows = Vec::with_capacity(entries.len());
        let tx = self.connection.transaction().map_err(io::Error::other)?;
        for (ptr, id) in &self.rows {
            if let Some(slot) = keep.get_mut(&ptr.as_ptr())
                && slot.is_none()
            {
                *slot = Some(*id);
            } else {
                tx.execute("DELETE FROM clips WHERE nonce = ?1", [id])
                    .map_err(io::Error::other)?;
            }
        }
        for clip in entries {
            let ptr = Arc::downgrade(clip);
            let id = if let Some(id) = keep.remove(&ptr.as_ptr()).flatten() {
                id
            } else {
                let (nonce, data) = seal(&self.cipher, RECORD, clip.as_ref())?;
                tx.execute("INSERT INTO clips VALUES (?1, ?2)", params![nonce, data])
                    .map_err(io::Error::other)?;
                nonce
            };
            rows.push((ptr, id));
        }
        let ids: Vec<_> = rows.iter().map(|(_, id)| *id).collect();
        save_index(&tx, &self.cipher, &ids)?;
        tx.commit().map_err(io::Error::other)?;
        self.rows = rows;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{Format, Item, Source};
    use crate::storage::tests::TestKeys;

    #[test]
    fn encrypted_and_incremental() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        let keys = TestKeys::default();
        let (mut db, _) = Database::load(&path, &keys, 40).unwrap();
        let secret = "test-plaintext 🗝\n\r \0";
        let mut rich = Clip::sample(secret);
        rich.items.push(Item(vec![Format {
            kind: "public.png".into(),
            expanded_len: None,
            data: vec![0, 255, 0, 1],
        }]));
        rich.source = Source {
            name: Some("Secret App".into()),
            path: Some("/secret/location".into()),
            time: Some(123),
        };
        let entries = vec![Arc::new(rich), Arc::new(Clip::sample("another clip"))];
        db.save(&entries).unwrap();
        let first_id = db.rows[0].1;
        let old_header = db
            .connection
            .query_row("SELECT nonce FROM history", [], |row| row.get::<_, Id>(0))
            .unwrap();
        db.save(&[entries[0].clone()]).unwrap();
        assert_eq!(first_id, db.rows[0].1);
        assert_ne!(
            old_header,
            db.connection
                .query_row("SELECT nonce FROM history", [], |row| row.get::<_, Id>(0))
                .unwrap()
        );
        assert_eq!(
            db.connection
                .query_row("SELECT COUNT(*) FROM clips", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            1
        );
        drop(db);
        let bytes = std::fs::read(&path).unwrap();
        for word in [
            secret,
            "another clip",
            "Secret App",
            "/secret/location",
            "public.png",
        ] {
            assert!(
                !bytes
                    .windows(word.len())
                    .any(|window| window == word.as_bytes())
            );
        }
        let (_, restored) = Database::load(&path, &keys, 40).unwrap();
        assert_eq!(restored.len(), 1);
        assert!(restored[0].items == entries[0].items);
        assert_eq!(restored[0].source.name, entries[0].source.name);
        assert_eq!(restored[0].source.path, entries[0].source.path);
        assert_eq!(restored[0].source.time, Some(123));
    }

    #[test]
    fn reordering_and_trimming_a_large_snapshot_reuses_only_the_survivors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        let keys = TestKeys::default();
        let (mut db, _) = Database::load(&path, &keys, 40).unwrap();
        let mut history: Snapshot = (0..1200)
            .map(|i| Arc::new(Clip::sample(&i.to_string())))
            .collect();
        db.save(&history).unwrap();
        let last = db.rows.last().unwrap().1;
        history.rotate_right(1);
        history.truncate(500);
        db.save(&history).unwrap();
        assert_eq!(db.rows[0].1, last);
        drop(db);
        let (mut db, recent) = Database::load(&path, &keys, 2).unwrap();
        assert_eq!(recent[0].preview(2_000).as_deref(), Some("1199"));
        assert_eq!(recent[1].preview(2_000).as_deref(), Some("0"));
        db.save(&recent).unwrap();
        let count: i64 = db
            .connection
            .query_row("SELECT COUNT(*) FROM clips", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 2);
        drop(db);
        assert_eq!(Database::load(&path, &keys, 1200).unwrap().1.len(), 2);
    }

    #[test]
    fn wrong_or_missing_key_creates_one_new_key_and_a_reusable_empty_database() {
        for missing in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("sample");
            let keys = TestKeys::default();
            let (mut db, _) = Database::load(&path, &keys, 40).unwrap();
            db.save(&[Arc::new(Clip::sample("original"))]).unwrap();
            let account = db.account.clone();
            drop(db);
            let old = keys.values.lock().unwrap().remove(&account).unwrap();
            if !missing {
                keys.values.lock().unwrap().insert(account.clone(), [1; 32]);
            }
            let (mut db, entries) = Database::load(&path, &keys, 40).unwrap();
            assert!(entries.is_empty());
            assert_ne!(db.account, account);
            let current = db.account.clone();
            {
                let values = keys.values.lock().unwrap();
                assert_eq!(values.len(), 1);
                assert!(values[&current] != old && values[&current] != [1; 32]);
            }
            assert_eq!(
                db.connection
                    .query_row("SELECT count(*) FROM clips", [], |r| r.get::<_, i64>(0))
                    .unwrap(),
                0
            );
            db.save(&[Arc::new(Clip::sample("new"))]).unwrap();
            drop(db);
            let (db, entries) = Database::load(&path, &keys, 40).unwrap();
            assert_eq!(db.account, current);
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].title().as_deref(), Some("new"));
        }
    }

    #[test]
    fn empty_history_also_authenticates_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        let keys = TestKeys::default();
        let (db, _) = Database::load(&path, &keys, 40).unwrap();
        let first = db.account.clone();
        drop(db);
        let (db, entries) = Database::load(&path, &keys, 40).unwrap();
        assert!(entries.is_empty());
        assert_eq!(db.account, first);
        drop(db);
        keys.values.lock().unwrap().insert(first.clone(), [42; 32]);
        let (db, entries) = Database::load(&path, &keys, 40).unwrap();
        assert!(entries.is_empty());
        assert_ne!(db.account, first);
    }

    #[test]
    fn failed_publication_cleans_up_the_new_key_and_preserves_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        let keys = TestKeys::default();
        let (mut db, _) = Database::load(&path, &keys, 40).unwrap();
        db.save(&[Arc::new(Clip::sample("original"))]).unwrap();
        let account = db.account.clone();
        drop(db);
        let original = std::fs::read(&path).unwrap();
        // Simulate a filesystem error just before the final rename.
        std::fs::create_dir(dir.path().join("sample-wal")).unwrap();
        assert!(Database::fresh(&path, &keys).is_err());
        assert!(std::fs::read(&path).unwrap() == original);
        let values = keys.values.lock().unwrap();
        assert_eq!(values.len(), 1);
        assert!(values.contains_key(&account));
    }

    #[test]
    fn transient_failure_does_not_replace_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        let keys = TestKeys::default();
        let (mut db, _) = Database::load(&path, &keys, 40).unwrap();
        db.save(&[Arc::new(Clip::sample("original"))]).unwrap();
        drop(db);
        let original = std::fs::read(&path).unwrap();
        let locked = TestKeys {
            locked: true,
            ..keys.clone()
        };
        let unavailable = TestKeys {
            fail_creation: true,
            ..TestKeys::default()
        };
        for failure in [locked, unavailable] {
            assert!(Database::load(&path, &failure, 40).is_err());
            assert!(std::fs::read(&path).unwrap() == original);
        }
        let (_, entries) = Database::load(&path, &keys, 40).unwrap();
        assert_eq!(entries[0].title().as_deref(), Some("original"));
    }

    #[test]
    fn damaged_index_or_record_discards_the_whole_snapshot_and_replaces_the_key() {
        for damage in [
            "UPDATE history SET nonce=0;",
            "UPDATE history SET data=x'00';",
            "DELETE FROM history;",
            "UPDATE clips SET data=x'00';",
            "UPDATE clips SET data='invalid';",
            "DELETE FROM clips;",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("sample");
            let keys = TestKeys::default();
            let (mut db, _) = Database::load(&path, &keys, 40).unwrap();
            db.save(&[Arc::new(Clip::sample("A")), Arc::new(Clip::sample("B"))])
                .unwrap();
            db.connection.execute_batch(damage).unwrap();
            let previous = db.account.clone();
            drop(db);
            let (db, entries) = Database::load(&path, &keys, 40).unwrap();
            assert!(entries.is_empty());
            assert_ne!(previous, db.account);
            let current = db.account.clone();
            drop(db);
            let (db, entries) = Database::load(&path, &keys, 40).unwrap();
            assert!(entries.is_empty());
            assert_eq!(db.account, current);
        }
    }

    #[test]
    fn a_failed_transaction_preserves_the_previous_snapshot_and_row_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        let keys = TestKeys::default();
        let (mut db, _) = Database::load(&path, &keys, 40).unwrap();
        let entries: Vec<_> = ["A", "B", "C"]
            .map(|text| Arc::new(Clip::sample(text)))
            .into();
        db.save(&entries).unwrap();
        db.connection.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON history BEGIN SELECT RAISE(ABORT, 'test'); END;").unwrap();
        assert!(db.save(&entries[1..]).is_err());
        assert_eq!(db.rows.len(), 3);
        drop(db);
        let (mut db, recent) = Database::load(&path, &keys, 2).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].preview(2_000).unwrap(), "A");
        db.connection.execute_batch("DROP TRIGGER fail;").unwrap();
        db.save(&recent).unwrap();
        drop(db);
        assert_eq!(Database::load(&path, &keys, 40).unwrap().1.len(), 2);
    }
}
