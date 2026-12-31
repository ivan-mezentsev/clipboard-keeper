//! One service per application. The account names an encryption key, never a build.
use super::Keys;
use aes_gcm::{Aes256Gcm, KeyInit};
use objc2_security::{
    SecKeychain as KeychainRef, errSecAuthFailed, errSecDecode, errSecInteractionNotAllowed,
    errSecInteractionRequired, errSecItemNotFound, errSecNoAccessForItem, kSecUnlockStateStatus,
};
use security_framework::os::macos::keychain::SecKeychain;
use std::{io, ptr};
use zeroize::Zeroizing;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecKeychainGetStatus(keychain: *const KeychainRef, status: *mut u32) -> i32;
}

pub(super) struct Keychain<'a>(pub &'a str);

fn unlocked() -> io::Result<()> {
    let mut status = 0;
    // SAFETY: null selects the default keychain. The output is a live UInt32.
    let result = unsafe { SecKeychainGetStatus(ptr::null(), &mut status) };
    if result == 0 && status & kSecUnlockStateStatus != 0 {
        Ok(())
    } else {
        Err(io::Error::other("login keychain unavailable"))
    }
}

impl Keys for Keychain<'_> {
    fn read(&self, account: &str) -> io::Result<Option<Aes256Gcm>> {
        let _quiet = SecKeychain::disable_user_interaction().map_err(io::Error::other)?;
        let keychain = SecKeychain::default().map_err(io::Error::other)?;
        match keychain.find_generic_password(self.0, account) {
            Ok((bytes, _)) => Ok(Aes256Gcm::new_from_slice(&bytes).ok()),
            Err(error)
                if [
                    errSecItemNotFound,
                    errSecAuthFailed,
                    errSecInteractionNotAllowed,
                    errSecInteractionRequired,
                    errSecNoAccessForItem,
                    errSecDecode,
                ]
                .contains(&error.code()) =>
            {
                // A locked keychain and a denied item can return the same status.
                unlocked()?;
                Ok(None)
            }
            Err(error) => Err(io::Error::other(error)),
        }
    }

    fn create(&self, account: &str) -> io::Result<Aes256Gcm> {
        let _quiet = SecKeychain::disable_user_interaction().map_err(io::Error::other)?;
        unlocked()?;
        let keychain = SecKeychain::default().map_err(io::Error::other)?;
        let mut key = Zeroizing::new([0; 32]);
        getrandom::fill(key.as_mut()).map_err(io::Error::other)?;
        keychain
            .add_generic_password(self.0, account, &key[..])
            .map_err(io::Error::other)?;
        let (stored, item) = keychain
            .find_generic_password(self.0, account)
            .map_err(io::Error::other)?;
        if *stored != key[..] {
            item.delete();
            return Err(io::Error::other("cannot verify the new history key"));
        }
        Ok(Aes256Gcm::new((&*key).into()))
    }

    fn remove(&self, account: &str) {
        if let Ok(_quiet) = SecKeychain::disable_user_interaction()
            && let Ok(keychain) = SecKeychain::default()
            && let Ok((_, item)) = keychain.find_generic_password(self.0, account)
        {
            item.delete();
        }
    }
}

/// Exercise the real non-interactive Keychain and SQLite paths on disposable data.
#[cfg(debug_assertions)]
pub(crate) fn check() -> io::Result<()> {
    use super::database::Database;
    use crate::clip::Clip;
    use std::sync::Arc;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.sqlite3");
    let suffix = getrandom::u64().map_err(io::Error::other)?;
    let service = format!("{}.test.{suffix:x}", crate::BUNDLE_ID);
    let keys = Keychain(&service);
    let (mut db, entries) = Database::load(&path, &keys, 40)?;
    assert!(entries.is_empty());
    db.save(&[Arc::new(Clip::sample("before"))])?;
    let original = db.account.clone();
    drop(db);
    let (db, entries) = Database::load(&path, &keys, 40)?;
    assert_eq!(entries[0].title().as_deref(), Some("before"));
    assert_eq!(db.account, original);
    drop(db);
    {
        let _quiet = SecKeychain::disable_user_interaction().map_err(io::Error::other)?;
        let chain = SecKeychain::default().map_err(io::Error::other)?;
        let (_, mut item) = chain
            .find_generic_password(&service, &original)
            .map_err(io::Error::other)?;
        item.set_password(&[42; 32]).map_err(io::Error::other)?;
    }
    let (mut db, entries) = Database::load(&path, &keys, 40)?;
    assert!(entries.is_empty());
    assert!(keys.read(&original)?.is_none());
    let current = db.account.clone();
    assert_ne!(current, original);
    db.save(&[Arc::new(Clip::sample("after"))])?;
    drop(db);
    let (db, entries) = Database::load(&path, &keys, 40)?;
    assert_eq!(db.account, current);
    assert_eq!(entries[0].title().as_deref(), Some("after"));
    db.forget(&path, &keys)?;
    assert!(keys.read(&current)?.is_none());
    println!("Keychain: silent reset, new key, reopen and cleanup passed");
    Ok(())
}
