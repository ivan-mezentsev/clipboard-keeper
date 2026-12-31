//! Debug-only AppKit integration check. No general pasteboard, user settings,
//! Accessibility prompts, synthesized system input or persistent history.
mod history_menu;

use super::*;
use crate::{
    clip::{Format, Item},
    settings::Shortcut,
};
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::AnyThread;
use objc2_foundation::{NSBundle, NSDate, NSDictionary, NSPoint, NSString, ns_string};
use std::{fs, io, time::Duration};

fn snapshot(window: &NSWindow) -> Retained<NSBitmapImageRep> {
    let view = window.contentView().unwrap();
    let view = if window.styleMask().contains(NSWindowStyleMask::Titled) {
        // SAFETY: The window owns its frame view throughout display capture.
        unsafe { view.superview() }.unwrap()
    } else {
        view
    };
    view.layoutSubtreeIfNeeded();
    window.displayIfNeeded();
    let bounds = view.bounds();
    let bitmap = view.bitmapImageRepForCachingDisplayInRect(bounds).unwrap();
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &bitmap);
    bitmap
}

fn capture(window: &NSWindow, name: &str) -> io::Result<()> {
    let bitmap = snapshot(window);
    // SAFETY: PNG supports the empty defaults dictionary.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .unwrap();
    fs::write(format!("target/ui/{name}.png"), png.to_vec())
}

fn key(controller: &Controller, code: u16, mask: NSEventModifierFlags) {
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::new(0.,0.), mask, 0., 0, None, ns_string!(""), ns_string!(""), false, code,
    ).unwrap();
    assert!(controller.local_event(&event));
}

pub fn check(mtm: MainThreadMarker) -> io::Result<()> {
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if std::env::args().any(|arg| arg == "-AppleLanguages") {
        let requested = NSUserDefaults::standardUserDefaults()
            .stringArrayForKey(ns_string!("AppleLanguages"))
            .and_then(|languages| languages.firstObject())
            .unwrap()
            .to_string();
        let selected = NSBundle::mainBundle()
            .preferredLocalizations()
            .firstObject()
            .unwrap()
            .to_string();
        assert!(
            requested == selected || requested.starts_with(&format!("{selected}-")),
            "Requested {requested}, got {selected}"
        );
        if selected == "sr-Latn" {
            assert_eq!(tr("Search history").to_string(), "Pretraži istoriju");
        }
    }
    fs::create_dir_all("target/ui")?;
    let suffix = getrandom::u64().map_err(io::Error::other)?;
    let suite = NSString::from_str(&format!("{}.check.{suffix:x}", crate::BUNDLE_ID));
    let defaults =
        NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&suite)).unwrap();
    let result = crate::platform::clipboard::with_test_board(|board| {
        exercise(mtm, board, defaults.clone(), &suite)
    });
    defaults.removePersistentDomainForName(&suite);
    result
}

fn exercise(
    mtm: MainThreadMarker,
    board: Retained<NSPasteboard>,
    defaults: Retained<NSUserDefaults>,
    suite: &NSString,
) -> io::Result<()> {
    let app = NSApplication::sharedApplication(mtm);
    let settings = Settings {
        menu_pastes: false,
        sticky: true,
        suppress_accessibility: true,
        ..Settings::default()
    };
    let controller = Controller::new(
        mtm,
        settings,
        Vec::new(),
        None,
        Clipboard::new(board.clone()),
        defaults,
    );
    let state = controller.ivars();
    app.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    state.settings.set(Settings {
        shortcut: None,
        ..settings
    });
    // Launch via the real NSApplication delegate. Stop the event loop with a
    // private wakeup event before driving the controls synchronously.
    let when = DispatchTime::try_from(Duration::from_millis(350)).unwrap();
    let _ = DispatchQueue::main().after(when, || {
        let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
        app.stop(None);
        let wakeup = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined, NSPoint::new(0., 0.), NSEventModifierFlags::empty(), 0., 0, None, 0, 0, 0,
        ).unwrap();
        app.postEvent_atStart(&wakeup, true);
    });
    app.run();
    assert!(
        state.status.get().is_some(),
        "launch delegate installed status item"
    );
    if std::env::args().any(|arg| arg == "--idle") {
        // Measure the real main run loop after a warm-up, without opening any panels.
        // Show cumulative CPU time and resident memory in KiB for this process only.
        for seconds in [2., 30.] {
            NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
            let status = std::process::Command::new("/bin/ps")
                .args([
                    "-o",
                    "pid,etime,time,rss",
                    "-p",
                    &std::process::id().to_string(),
                ])
                .status()?;
            assert!(status.success());
        }
        assert!(state.history.borrow().entries().is_empty());
        assert!(state.menu.get().is_none() && state.bezel.get().is_none());
        controller.shutdown();
        return Ok(());
    }
    state.settings.set(settings);
    {
        let mut keys = state.hotkeys.borrow_mut();
        let keys = keys.as_mut().unwrap();
        assert!(
            keys.set(Some(Shortcut {
                key: 9,
                modifiers: Shortcut::COMMAND
            }))
            .is_err()
        );
        let unique = Shortcut {
            key: 100,
            modifiers: Shortcut::MASK,
        };
        keys.set(Some(unique)).expect("register temporary ⌃⌥⇧⌘F8");
        keys.set(None).unwrap();
    }
    let menu = controller.menu();
    let bezel = controller.bezel();
    assert!(bezel.panel.canBecomeKeyWindow());
    assert!(menu.panel.canBecomeKeyWindow());
    history_menu::status_icons(mtm)?;
    let prefs = controller.prefs();
    for id in preferences::identifiers().iter() {
        prefs.select(&controller, &id);
        prefs.check_labels();
        capture(&prefs.window, &format!("settings-{id}"))?;
    }
    prefs.check_controls(&controller);
    let external = Clipboard::new(board.clone());
    let mut sample = Clip::sample("external test\r\n  Ćao!\0🌱");
    sample.items[0].0.push(Format {
        kind: "org.example.test".into(),
        expanded_len: None,
        data: vec![0, 63, 255, 75],
    });
    sample.items.push(Item(vec![Format {
        kind: "public.file-url".into(),
        expanded_len: None,
        data: b"file:///tmp/test".to_vec(),
    }]));
    let own = external.write(&sample).unwrap();
    assert_eq!(external.changed(), None);
    assert!(external.write(&Clip::sample("")).is_none());
    assert_eq!(board.changeCount(), own);
    for _ in 0..200 {
        NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
        if !state.history.borrow().entries().is_empty() {
            break;
        }
    }
    assert!(state.history.borrow().entries()[0].items == sample.items);
    controller.clear_history();
    let mut first = Clip::sample("Meeting notes · Winter release");
    first.source.name = Some("Notes".into());
    first.source.path = Some("/System/Applications/Notes.app".into());
    controller.add_clip(first);
    for (i, text) in [
        "   Drizzle on the water\nPretraži ceo tekst",
        "https://developer.apple.com/documentation/appkit/nspasteboard/changeCount",
        "Berlin → Istanbul  •  12:00–15:50  •  Terminal 1",
        "Roadmap.md",
        "cargo clippy --release",
        "fn main() {\n    println!(\"Hello, world!\");\n}",
        "Walk to the old ferry terminal at ten o'clock and meet at the entrance",
        "Pošalji poruku",
        "Domaća kafa ☕",
        "2026-12-31",
        "Pripremi aplikaciju za proveru na računaru MacBook Pro",
    ]
    .into_iter()
    .enumerate()
    {
        let mut clip = Clip::sample(text);
        let (name, path) = [
            ("Notes", "/System/Applications/Notes.app"),
            ("Safari", "/Applications/Safari.app"),
            ("Calendar", "/System/Applications/Calendar.app"),
            ("Finder", "/System/Library/CoreServices/Finder.app"),
            ("Terminal", "/System/Applications/Utilities/Terminal.app"),
            ("TextEdit", "/System/Applications/TextEdit.app"),
        ][i % 6];
        clip.source.name = Some(name.into());
        clip.source.path = Some(path.into());
        clip.source.time = Some(1784744000 + 60 * i as i64);
        controller.add_clip(clip);
    }
    let mut sample = Clip::sample(
        "How to build Clipboard Keeper\n\n    cargo test --release\n    cargo clippy --release\n\nOpen the app and press ⇧⌘V.",
    );
    sample.source.name = Some("TextEdit".into());
    sample.source.path = Some("/System/Applications/TextEdit.app".into());
    sample.source.time = Some(1784745000);
    controller.add_clip(sample);
    menu.panel.setAlphaValue(0.);
    bezel.panel.setAlphaValue(0.);
    let previous_app = system::frontmost_pid();
    controller.show_menu();
    assert_eq!(system::frontmost_pid(), previous_app);
    assert!(
        menu.search.currentEditor().is_some(),
        "search should be focused"
    );
    assert_eq!(menu.len(), 13);
    NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.12));
    capture(&menu.panel, "menu")?;
    history_menu::preview(&controller)?;
    let search_event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::new(0.,0.), NSEventModifierFlags::empty(), 0., menu.panel.windowNumber(), None,
        ns_string!("PRETRAŽI"), ns_string!("PRETRAŽI"), false, 35,
    ).unwrap();
    app.sendEvent(&search_event);
    NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.03));
    assert_eq!(menu.search.stringValue().to_string(), "PRETRAŽI");
    assert_eq!(menu.index(0), Some(11));
    key(&controller, 125, NSEventModifierFlags::empty());
    assert_eq!(menu.table.selectedRow(), 0);
    key(&controller, 36, NSEventModifierFlags::empty());
    assert_eq!(
        board
            .stringForType(ns_string!("public.utf8-plain-text"))
            .unwrap()
            .to_string(),
        "   Drizzle on the water\nPretraži ceo tekst"
    );
    assert!(state.clipboard.changed().is_none());
    controller.hotkey();
    capture(&bezel.panel, "bezel")?;
    assert_eq!(system::frontmost_pid(), previous_app);
    controller.hotkey();
    assert_eq!(state.history.borrow().cursor(), 1);
    key(&controller, 53, NSEventModifierFlags::empty());
    controller.hotkey();
    assert_eq!(state.history.borrow().cursor(), 1);
    key(&controller, 51, NSEventModifierFlags::empty());
    assert_eq!(state.history.borrow().entries().len(), 12);
    key(&controller, 36, NSEventModifierFlags::Function);
    assert_eq!(
        board
            .stringForType(ns_string!("public.utf8-plain-text"))
            .unwrap()
            .to_string(),
        "2026-12-31"
    );
    assert!(!bezel.panel.isVisible());
    controller.show_menu();
    menu.search.setStringValue(ns_string!("missing"));
    controller.refresh_menu(Refresh::Filter);
    assert_eq!(menu.len(), 0);
    external
        .write(&Clip::sample("new while menu is open"))
        .unwrap();
    controller.poll_clipboard();
    for _ in 0..100 {
        NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
        if menu.len() > 0 {
            break;
        }
    }
    assert_eq!(menu.search.stringValue().length(), 0);
    assert_eq!(menu.table.numberOfRows(), 13);
    history_menu::before_click(&controller);
    let location = menu.table.convertPoint_toView(NSPoint::new(10., 13.), None);
    let mouse = |kind, count| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind, location, NSEventModifierFlags::empty(), 0., menu.panel.windowNumber(), None, 1, count, 1.,
    ).unwrap()
    };
    app.postEvent_atStart(&mouse(NSEventType::LeftMouseUp, 1), true);
    app.sendEvent(&mouse(NSEventType::LeftMouseDown, 1));
    assert!(!menu.panel.isVisible() && !bezel.panel.isVisible());
    assert!(state.clipboard.changed().is_none());
    controller.apply(Settings {
        capacity: 999,
        ..settings
    });
    for i in 0..1_000 {
        controller.add_clip(Clip::sample(&format!("Entry {i}")));
    }
    controller.show_menu();
    assert_eq!(menu.table.numberOfRows(), 999);
    history_menu::scroll(&controller)?;
    key(&controller, 126, NSEventModifierFlags::empty());
    assert_eq!(menu.table.selectedRow(), 998);
    assert_eq!(menu.visible_arrows(), (true, false));
    key(&controller, 36, NSEventModifierFlags::empty());
    assert_eq!(
        board
            .stringForType(ns_string!("public.utf8-plain-text"))
            .unwrap()
            .to_string(),
        "Entry 1"
    );
    controller.apply(Settings {
        capacity: 10,
        promote: true,
        ..settings
    });
    controller.hotkey();
    key(&controller, 119, NSEventModifierFlags::empty());
    assert_eq!(state.history.borrow().cursor(), 9);
    key(&controller, 76, NSEventModifierFlags::empty());
    assert_eq!(
        state.history.borrow().entries()[0].preview(2_000).unwrap(),
        "Entry 990"
    );
    assert_eq!(state.history.borrow().cursor(), 0);
    controller.hotkey();
    controller.apply(Settings {
        width: 200.,
        height: 200.,
        ..settings
    });
    capture(&bezel.panel, "compact")?;
    for _ in 0..10 {
        key(&controller, 51, NSEventModifierFlags::empty());
    }
    assert!(state.history.borrow().entries().is_empty());
    capture(&bezel.panel, "empty")?;
    let count = board.changeCount();
    key(&controller, 36, NSEventModifierFlags::empty());
    assert_eq!(board.changeCount(), count);

    let png = include_bytes!("../../tests/fixtures/clipboard.png");
    let mut picture = Clip::sample("");
    picture.items[0].0[0].kind = "public.png".into();
    picture.items[0].0[0].data = png.to_vec();
    picture.source.name = Some("Example with a very long application name".into());
    picture.source.path = Some("/System/Applications/Preview.app".into());
    picture.source.time = Some(1784745000);
    let title = window::content_label(&picture, picture.title().as_deref());
    assert!(title.to_string().starts_with(&tr("Image").to_string()));
    controller.add_clip(picture);
    controller.show_menu();
    history_menu::before_click(&controller);
    capture(&bezel.panel, "image-hover")?;
    controller.hotkey();
    assert!(!menu.panel.isVisible());
    assert!(bezel.panel.isVisible() && !bezel.panel.ignoresMouseEvents());
    capture(&bezel.panel, "image")?;
    key(&controller, 76, NSEventModifierFlags::empty());
    assert_eq!(
        board
            .dataForType(ns_string!("public.png"))
            .unwrap()
            .to_vec(),
        png
    );
    assert!(state.clipboard.changed().is_none());
    controller.clear_history();
    history_menu::deletion(&controller, &board)?;
    history_menu::row_layout(&controller)?;
    controller.apply(Settings {
        sticky: false,
        ..settings
    });
    controller.add_clip(Clip::sample("release test"));
    controller.hotkey();
    state.target.set(None);
    for flags in [NSEventModifierFlags::Shift, NSEventModifierFlags::empty()] {
        let release = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::FlagsChanged, NSPoint::new(0.,0.), flags, 0., bezel.panel.windowNumber(), None,
            ns_string!(""), ns_string!(""), false, 56,
        ).unwrap();
        app.sendEvent(&release);
        assert_eq!(bezel.panel.isVisible(), !flags.is_empty());
    }
    assert_eq!(
        board
            .stringForType(ns_string!("public.utf8-plain-text"))
            .unwrap()
            .to_string(),
        "release test"
    );
    controller.hotkey();
    state.target.set(None);
    for clicks in [1, 2] {
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType::LeftMouseUp, NSPoint::new(70.,60.), NSEventModifierFlags::empty(), 0., bezel.panel.windowNumber(), None, 1, clicks, 1.,
        ).unwrap();
        assert_eq!(controller.local_event(&event), clicks == 2);
        assert_eq!(bezel.panel.isVisible(), clicks == 1);
    }
    let write = external.write(&Clip::sample("pending test")).unwrap();
    controller.poll_clipboard();
    controller.clear_history();
    NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.05));
    assert_eq!(board.changeCount(), write);
    assert!(state.history.borrow().entries().is_empty());
    let write = external.write(&Clip::sample("between polls")).unwrap();
    controller.clear_history();
    assert_eq!(state.clipboard.changed(), None);
    assert_eq!(board.changeCount(), write);
    let expected = Settings {
        shortcut: None,
        capacity: 1_200,
        opacity: 0.6,
        icon: 3,
        menu_width: 512.,
        preview_delay: 0.7,
        menu_icons: false,
        menu_delete: false,
        delete_shortcut: Shortcut {
            key: 51,
            modifiers: Shortcut::OPTION,
        },
        reset_search: false,
        case_sensitive: true,
        page_step: 8,
        text_limit: 800,
        font_size: 18.,
        save: crate::settings::Save::Never,
        ..settings
    };
    controller.apply(expected);
    controller.shutdown();
    assert!(state.hotkeys.borrow().is_none());
    assert!(state.timer.borrow().is_none());
    let reloaded = NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(suite)).unwrap();
    assert_eq!(Settings::load(&reloaded), expected);
    println!("AppKit smoke check passed");
    Ok(())
}
