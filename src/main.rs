mod clip;
mod history;
mod platform;
mod settings;
mod storage;
mod ui;

use objc2::{MainThreadMarker, rc::autoreleasepool};
use objc2_foundation::{NSBundle, NSUserDefaults, ns_string};
use settings::Settings;
use std::{
    env,
    fs::{DirBuilder, File},
    io,
    os::unix::fs::DirBuilderExt,
};
use storage::Storage;

const BUNDLE_ID: &str = "io.github.ivan-mezentsev.clipboard-keeper";

fn main() -> io::Result<()> {
    let mtm = MainThreadMarker::new().expect("main thread");
    #[cfg(debug_assertions)]
    match env::args().nth(1).as_deref() {
        Some("--check-ui") => return autoreleasepool(|_| ui::check(mtm)),
        Some("--check-keychain") => return storage::check_keychain(),
        _ => {}
    }

    // A standalone Cargo executable has a different signing identity. It must
    // never interpret its own Keychain denial as damage to the app's history.
    if !autoreleasepool(|_| {
        NSBundle::mainBundle().bundleIdentifier().as_deref() == Some(ns_string!(BUNDLE_ID))
    }) {
        return Err(io::Error::other(
            "Launch Clipboard Keeper.app built by scripts/build-app.sh",
        ));
    }

    let root = env::home_dir()
        .ok_or_else(|| io::Error::other("No home directory"))?
        .join("Library/Application Support")
        .join(BUNDLE_ID);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)?;
    let lock = File::options()
        .create(true)
        .append(true)
        .open(root.join("instance.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(()),
        Err(std::fs::TryLockError::Error(err)) => return Err(err),
    }
    autoreleasepool(|_| {
        let defaults = NSUserDefaults::standardUserDefaults();
        let settings = Settings::load(&defaults);
        let (storage, entries) = Storage::start(
            root.join("history.sqlite3"),
            settings.save,
            settings.capacity,
        );
        ui::run(mtm, settings, entries, storage, defaults);
    });
    Ok(())
}
