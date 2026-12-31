//! The events in these checks are delivered only to the test app's own views.
use super::*;
use crate::ui::menu::icons;
use objc2_core_graphics::{CGEvent, CGScrollEventUnit};
use std::collections::HashSet;

fn run_for(seconds: f64) {
    NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
}

pub(super) fn status_icons(mtm: MainThreadMarker) -> io::Result<()> {
    let window = window::panel(mtm, false);
    let content = window::background(&window, NSVisualEffectMaterial::Menu, 10.);
    window.setFrame_display(window::rect(0., 0., 264., 92.), false);
    let mut representations = HashSet::new();
    for i in 0..icons::NAMES.len() {
        for (size, y) in [(18., 9.), (36., 45.)] {
            let image = icons::status_icon(i, size).unwrap();
            assert!(image.isTemplate());
            if size == 18. {
                assert!(
                    representations.insert(image.TIFFRepresentation().unwrap().to_vec()),
                    "every menu bar icon must have a distinct mask"
                );
            }
            let icon = NSImageView::new(mtm);
            icon.setFrame(window::rect(6. + 63. * i as f64, y, 63., size));
            icon.setContentTintColor(Some(&NSColor::labelColor()));
            icon.setImage(Some(&image));
            content.addSubview(&icon);
        }
    }
    // SAFETY: These are immutable appearance names on the supported macOS versions.
    let themes = unsafe {
        [
            ("dark", NSAppearanceNameDarkAqua),
            ("light", NSAppearanceNameAqua),
        ]
    };
    for (name, theme) in themes {
        window.setAppearance(NSAppearance::appearanceNamed(theme).as_deref());
        capture(&window, &format!("status-{name}"))?;
    }
    Ok(())
}

fn motion(owner: &Controller, location: NSPoint) {
    let menu = owner.menu();
    let moved = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::MouseMoved, location, NSEventModifierFlags::empty(), 0., menu.panel.windowNumber(), None, 1, 0, 0.,
    ).unwrap();
    NSApplication::sharedApplication(owner.mtm()).sendEvent(&moved);
}

fn hover(owner: &Controller, row: isize, x: f64) {
    let table = &owner.menu().table;
    let frame = table.rectOfRow(row);
    let point = table.convertPoint_toView(
        NSPoint::new(x, frame.origin.y + frame.size.height / 2.),
        None,
    );
    motion(owner, point);
    assert_eq!(table.selectedRow(), row);
}

// Preserve both panels' native screen coordinates without reading the desktop.
fn capture_panels(menu: &NSPanel, preview: &NSPanel) -> io::Result<()> {
    let bounds = objc2_foundation::NSUnionRect(menu.frame(), preview.frame());
    let scene = window::panel(menu.mtm(), false);
    scene.setFrame_display(bounds, false);
    let view = scene.contentView().unwrap();
    for panel in [preview, menu] {
        let mut rect = panel.frame();
        rect.origin.x -= bounds.origin.x;
        rect.origin.y -= bounds.origin.y;
        let image = NSImage::initWithSize(NSImage::alloc(), rect.size);
        image.addRepresentation(&snapshot(panel));
        let content = NSImageView::initWithFrame(NSImageView::alloc(menu.mtm()), rect);
        content.setImage(Some(&image));
        view.addSubview(&content);
    }
    capture(&scene, "preview")
}

pub(super) fn preview(owner: &Controller) -> io::Result<()> {
    let state = owner.ivars();
    let menu = owner.menu();
    let panel = &owner.bezel().panel;
    let original = state.settings.get();
    assert_eq!(menu.visible_arrows(), (false, false));
    let cursor = state.history.borrow().cursor();
    let editor = menu.search.currentEditor().unwrap();
    hover(owner, 6, 14.);
    run_for(0.15);
    assert!(!panel.isVisible());
    hover(owner, 6, 106.);
    run_for(2.95);
    assert!(panel.isVisible() && panel.ignoresMouseEvents());
    assert!(!panel.isKeyWindow());
    assert_eq!(editor, menu.search.currentEditor().unwrap());
    assert_eq!(state.history.borrow().cursor(), cursor);
    let card = panel.frame();
    let list = menu.panel.frame();
    assert!(
        card.origin.x + card.size.width < list.origin.x
            || list.origin.x + list.size.width < card.origin.x
    );
    capture(panel, "hover")?;
    capture(&menu.panel, "highlight")?;
    capture_panels(&menu.panel, panel)?;
    // SAFETY: The immutable light appearance name is available on macOS 10.14+.
    let light = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua });
    menu.panel.setAppearance(light.as_deref());
    capture(&menu.panel, "menu-light")?;
    menu.panel.setAppearance(None);
    hover(owner, 8, 60.);
    assert!(!panel.isVisible());
    motion(owner, NSPoint::new(0., 0.));
    owner.apply(Settings {
        preview_delay: 0.,
        menu_icons: false,
        ..original
    });
    hover(owner, 2, 70.);
    run_for(0.15);
    assert!(!panel.isVisible());
    capture(&menu.panel, "no-icons")?;
    owner.apply(Settings {
        preview_delay: 0.1,
        ..original
    });
    hover(owner, 0, 70.);
    run_for(0.15);
    assert!(panel.isVisible());
    motion(owner, NSPoint::new(0., 0.));
    assert!(!panel.isVisible());
    owner.apply(original);
    Ok(())
}

pub(super) fn scroll(owner: &Controller) -> io::Result<()> {
    let menu = owner.menu();
    let scroll = menu.table.enclosingScrollView().unwrap();
    assert!(!scroll.hasVerticalScroller());
    assert_eq!(menu.visible_arrows(), (false, true));
    let original = owner.ivars().settings.get();
    owner.apply(Settings {
        preview_delay: 0.1,
        ..original
    });
    hover(owner, 1, 84.);
    run_for(0.15);
    assert!(owner.bezel().panel.isVisible());
    let wheel =
        CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Line, 1, -3, 0, 0).unwrap();
    let event = NSEvent::eventWithCGEvent(&wheel).unwrap();
    scroll.scrollWheel(&event);
    run_for(0.16);
    assert!(
        menu.table.selectedRow() > 1,
        "a stationary pointer follows the row after scrolling"
    );
    assert!(owner.bezel().panel.isVisible());
    assert!(
        scroll.contentView().bounds().origin.y > 0.,
        "wheel scrolls without a scrollbar"
    );
    assert_eq!(menu.visible_arrows(), (true, true));
    capture(&menu.panel, "scroll")?;
    let start = scroll.contentView().bounds().origin.y;
    let band = scroll.frame().origin.y - 5.;
    motion(owner, NSPoint::new(100., band));
    assert!(!owner.bezel().panel.isVisible());
    run_for(0.45);
    motion(owner, NSPoint::ZERO);
    let end = scroll.contentView().bounds().origin.y;
    assert!(end > start);
    run_for(0.15);
    assert_eq!(scroll.contentView().bounds().origin.y, end);
    owner.apply(original);
    Ok(())
}

pub(super) fn deletion(owner: &Controller, board: &NSPasteboard) -> io::Result<()> {
    let state = owner.ivars();
    let menu = owner.menu();
    let original = state.settings.get();
    let change = board.changeCount();
    for text in ["Match A", "keep", "Match B", "other", "Match C"] {
        owner.add_clip(Clip::sample(text));
    }
    let settings = Settings {
        preview_delay: 0.1,
        reset_search: false,
        ..original
    };
    owner.apply(settings);
    owner.show_menu();
    menu.search.setStringValue(ns_string!("match"));
    owner.refresh_menu(Refresh::Filter);
    assert_eq!(menu.len(), 3);
    assert_eq!(menu.index(1), Some(2));
    hover(owner, 1, 58.);
    run_for(0.15);
    assert!(owner.bezel().panel.isVisible());
    let delete = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::ZERO, NSEventModifierFlags::Shift, 0., menu.panel.windowNumber(), None,
        ns_string!("\u{7f}"), ns_string!("\u{7f}"), false, 51,
    ).unwrap();
    NSApplication::sharedApplication(owner.mtm()).sendEvent(&delete);
    assert!(!owner.bezel().panel.isVisible() && menu.panel.isVisible());
    assert_eq!(menu.search.stringValue().to_string(), "match");
    assert_eq!(menu.len(), 2);
    assert_eq!(menu.table.selectedRow(), 1);
    assert_eq!(menu.index(1), Some(3));
    assert!(state.history.borrow().search("Match B", true).is_empty());
    capture(&menu.panel, "filtered")?;

    let backspace = |flags, repeat| {
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, NSPoint::ZERO, flags, 0., menu.panel.windowNumber(), None, ns_string!(""), ns_string!(""), repeat, 51,
        ).unwrap();
        owner.local_event(&event)
    };
    assert!(backspace(NSEventModifierFlags::Shift, true));
    assert_eq!(menu.len(), 2);
    owner.apply(Settings {
        menu_delete: false,
        ..settings
    });
    hover(owner, 0, 58.);
    assert!(!backspace(NSEventModifierFlags::Shift, false));
    assert_eq!(menu.len(), 2);
    let custom = Settings {
        delete_shortcut: Shortcut {
            key: 51,
            modifiers: Shortcut::OPTION,
        },
        ..settings
    };
    owner.apply(custom);
    assert!(
        !backspace(NSEventModifierFlags::Option, false),
        "no selection"
    );
    key(owner, 126, NSEventModifierFlags::empty());
    assert_eq!(menu.table.selectedRow(), 1);
    assert!(!backspace(NSEventModifierFlags::Shift, false));
    assert!(backspace(NSEventModifierFlags::Option, false));
    assert_eq!(menu.table.selectedRow(), 0);
    assert_eq!(menu.len(), 1);
    owner.add_clip(Clip::sample("unrelated"));
    assert_eq!(menu.search.stringValue().to_string(), "match");
    assert_eq!(menu.len(), 1);
    owner.apply(Settings {
        case_sensitive: true,
        ..custom
    });
    assert_eq!(menu.len(), 0);
    owner.apply(custom);
    key(owner, 125, NSEventModifierFlags::empty());
    key(owner, 51, NSEventModifierFlags::Option);
    assert_eq!(menu.len(), 0);
    assert_eq!(menu.table.selectedRow(), -1);
    assert!(menu.search.currentEditor().is_some());
    assert_eq!(state.history.borrow().entries().len(), 3);
    owner.apply(Settings {
        delete_shortcut: Shortcut {
            key: 51,
            modifiers: 0,
        },
        ..settings
    });
    menu.search.setStringValue(ns_string!("keep"));
    owner.refresh_menu(Refresh::Filter);
    menu.focus_search();
    hover(owner, 0, 72.);
    assert!(
        !backspace(NSEventModifierFlags::empty(), false),
        "plain backspace edits an active nonempty search"
    );
    assert_eq!(menu.len(), 1);
    key(owner, 125, NSEventModifierFlags::empty());
    assert!(backspace(NSEventModifierFlags::empty(), false));
    assert_eq!(menu.len(), 0);
    assert_eq!(board.changeCount(), change);
    owner.dismiss();
    owner.clear_history();
    owner.apply(original);
    Ok(())
}

pub(super) fn before_click(owner: &Controller) {
    owner.apply(Settings {
        preview_delay: 0.1,
        ..owner.ivars().settings.get()
    });
    hover(owner, 0, 10.);
    run_for(0.15);
    assert!(owner.bezel().panel.isVisible());
}

pub(super) fn row_layout(owner: &Controller) -> io::Result<()> {
    let menu = owner.menu();
    let state = owner.ivars();
    let original = state.settings.get();
    let table = &menu.table;
    let text = "illimitable • minimum • millions • ".repeat(12);
    owner.add_clip(Clip::sample(&format!(
        "{}tail in search",
        "i".repeat(1_000_000)
    )));
    owner.add_clip(Clip::sample(&format!(
        "{}narrow prefix",
        "\u{200b}".repeat(1000)
    )));
    owner.add_clip(Clip::sample(&text));
    owner.add_clip(Clip::sample(&"WWW • wide • WWW • large • ".repeat(12)));
    owner.add_clip(Clip::sample(
        &"Aplikacija za macOS napisana u Rustu. ".repeat(12),
    ));
    owner.add_clip(Clip::sample(&"Slova i sličice 🌍 ".repeat(30)));
    for (width, icons) in [(300., true), (900., false), (370., true)] {
        owner.apply(Settings {
            menu_width: width,
            menu_icons: icons,
            focus_search: false,
            ..original
        });
        owner.show_menu();
        assert!(menu.search.currentEditor().is_none());
        capture(&menu.panel, &format!("width-{width}"))?;
        let row = |index| {
            table
                .viewAtColumn_row_makeIfNecessary(0, index, true)
                .unwrap()
                .downcast::<NSTableCellView>()
                .unwrap()
        };
        let cell = row(3);
        // SAFETY: These subviews belong to the retained table cell.
        let (field, icon) = unsafe { (cell.textField().unwrap(), cell.imageView().unwrap()) };
        assert_eq!(field.stringValue().to_string(), text.trim_end());
        assert_eq!(field.lineBreakMode(), NSLineBreakMode::ByTruncatingTail);
        assert_eq!(field.maximumNumberOfLines(), 1);
        assert_eq!(table.rowHeight(), 26.);
        assert_eq!(icon.isHidden(), !icons);
        assert_eq!(icon.frame().size.height, table.rowHeight());
        assert_eq!(field.frame().origin.x, if icons { 27. } else { 2. });
        let end = field.frame().origin.x + field.frame().size.width;
        assert!((end - (menu.panel.frame().size.width - 10.)).abs() < 1.);
        // SAFETY: Each cell retains its field, which is returned retained.
        let title = |index| unsafe { row(index).textField().unwrap().stringValue() };
        assert!(title(4).to_string().ends_with("narrow prefix"));
        assert!(title(5).length() < 4096);
        assert_eq!(state.history.borrow().search("tail in search", true), [5]);
        owner.dismiss();
    }
    owner.apply(original);
    owner.clear_history();
    Ok(())
}
