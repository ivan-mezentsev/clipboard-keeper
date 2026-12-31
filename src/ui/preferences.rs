#[cfg(debug_assertions)]
mod check;
mod number;
mod page;
mod recorder;

use super::{
    Controller,
    window::{label, rect, screen, symbol, tr},
};
use crate::{
    platform::system,
    settings::{Save, Settings, Shortcut},
};
use objc2::{DefinedClass, MainThreadOnly, rc::Retained, runtime::ProtocolObject, sel};
use objc2_app_kit::*;
use objc2_foundation::{NSArray, NSString, ns_string};
use objc2_service_management::SMAppServiceStatus;
use page::Page;
use recorder::Binding;
use std::cell::Cell;

const TABS: [(&str, &str, f64); 5] = [
    ("General", "gearshape", 406.),
    ("Menu", "menubar.rectangle", 404.),
    ("Card", "rectangle.on.rectangle", 338.),
    ("Hotkeys", "keyboard", 236.),
    ("Appearance", "paintpalette", 348.),
];
const WIDTH: f64 = 540.;

const SAVE: isize = 1;
const CAPACITY: isize = 2;
const SKIP_CONSECUTIVE: isize = 3;
const DEDUPLICATE: isize = 4;
const PROMOTE: isize = 5;
const POLL_INTERVAL: isize = 6;
const PASTE_DELAY: isize = 7;
const LOGIN: isize = 8;
const REMINDER: isize = 9;
const ACCESS: isize = 10;

const ICON: isize = 11;
const MENU_WIDTH: isize = 12;
const MENU_ICONS: isize = 13;
const MENU_PASTES: isize = 14;
const MENU_DELETE: isize = 15;
const PREVIEW_DELAY: isize = 16;
const CONFIRM_CLEAR: isize = 17;
const FOCUS_SEARCH: isize = 18;
const RESET_SEARCH: isize = 19;
const CASE_SENSITIVE: isize = 20;

const STICKY: isize = 21;
const WRAP: isize = 22;
const DOUBLE_CLICK: isize = 23;
const SCROLL: isize = 24;
const DIGITS: isize = 25;
const SHORTCUT_NAVIGATION: isize = 26;
const PAGE_STEP: isize = 27;
const TEXT_LIMIT: isize = 28;
const IMAGES: isize = 29;

const RECORD: isize = 30;
const CLEAR: isize = 31;
const RECORD_DELETE: isize = 32;
const RESET_DELETE: isize = 33;
const NOTICE: isize = 34;

const OPACITY: isize = 35;
const PANEL_WIDTH: isize = 36;
const PANEL_HEIGHT: isize = 37;
const FONT_SIZE: isize = 38;
const SOURCE: isize = 39;
const SOURCE_ICON: isize = 40;
const TIME: isize = 41;
const INDEX: isize = 42;
const PASTE_STATUS: isize = 43;

// Associated controls share a base tag with their field or slider.
const STEP: isize = 100;
const VALUE: isize = 200;

pub fn identifiers() -> Retained<NSArray<NSToolbarItemIdentifier>> {
    NSArray::from_retained_slice(&TABS.map(|(name, _, _)| NSString::from_str(name)))
}

pub fn toolbar_item(
    owner: &Controller,
    id: &NSToolbarItemIdentifier,
) -> Option<Retained<NSToolbarItem>> {
    let (_, glyph, _) = TABS.iter().find(|(name, _, _)| *name == id.to_string())?;
    let item = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(owner.mtm()), id);
    let title = tr(&id.to_string());
    item.setLabel(&title);
    item.setPaletteLabel(&title);
    item.setImage(symbol(glyph).as_deref());
    item.setAutovalidates(false);
    // SAFETY: Controller defines changeTab: and owns the toolbar.
    unsafe {
        item.setTarget(Some(owner));
        item.setAction(Some(sel!(changeTab:)));
    }
    Some(item)
}

pub struct Preferences {
    pub window: Retained<NSWindow>,
    toolbar: Retained<NSToolbar>,
    recording: Cell<Option<Binding>>,
    tab: Cell<usize>,
}

impl Preferences {
    pub fn new(owner: &Controller) -> Self {
        let mtm = owner.mtm();
        // SAFETY: A retained, reusable NSWindow, always managed on the main thread.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(0., 0., WIDTH, TABS[0].2),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setDelegate(Some(ProtocolObject::from_ref(owner)));
        window.setRestorable(false);
        window.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces);
        window.setToolbarStyle(NSWindowToolbarStyle::Preference);
        let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), ns_string!("Settings"));
        toolbar.setDelegate(Some(ProtocolObject::from_ref(owner)));
        toolbar.setAllowsUserCustomization(true);
        toolbar.setAutosavesConfiguration(false);
        toolbar.setDisplayMode(NSToolbarDisplayMode::IconAndLabel);
        window.setToolbar(Some(&toolbar));
        window.center();
        Self {
            window,
            toolbar,
            recording: Cell::new(None),
            tab: Cell::new(0),
        }
    }

    pub fn show(&self, owner: &Controller) {
        self.select(owner, &NSString::from_str(TABS[self.tab.get()].0));
        self.window.makeKeyAndOrderFront(None);
    }

    pub fn select(&self, owner: &Controller, id: &NSString) {
        let name = id.to_string();
        let Some(index) = TABS.iter().position(|t| t.0 == name) else {
            return;
        };
        self.window.makeFirstResponder(None);
        self.recording.set(None);
        self.tab.set(index);
        self.window.setTitle(&tr(&name));
        self.toolbar.setSelectedItemIdentifier(Some(id));
        let content = rect(0., 0., WIDTH, TABS[index].2);
        let page = Page {
            owner,
            view: NSView::initWithFrame(NSView::alloc(owner.mtm()), content),
        };
        let settings = owner.ivars().settings.get();
        match name.as_str() {
            "General" => page.general(settings),
            "Menu" => page.menu(settings),
            "Card" => page.card(settings),
            "Hotkeys" => page.hotkeys(),
            "Appearance" => page.appearance(settings),
            _ => return,
        }
        let old = self.window.frame();
        let mut frame = self.window.frameRectForContentRect(content);
        frame.origin.x = old.origin.x;
        frame.origin.y = old.origin.y + old.size.height - frame.size.height;
        self.window.setContentView(None);
        self.window
            .setFrame_display_animate(frame, true, self.window.isVisible());
        self.window.setContentView(Some(&page.view));
        if name == "General" {
            self.refresh_access();
        } else if name == "Hotkeys" {
            self.update_recorder(owner);
        }
    }

    fn button(&self, tag: isize) -> Option<Retained<NSButton>> {
        self.control(tag)?.downcast().ok()
    }

    fn control(&self, tag: isize) -> Option<Retained<NSControl>> {
        self.window.contentView()?.viewWithTag(tag)?.downcast().ok()
    }

    pub fn refresh_access(&self) {
        // A login item can be approved or disabled while System Settings has focus.
        if let Some(button) = self.button(LOGIN) {
            button.setState(isize::from(
                system::login_status() == SMAppServiceStatus::Enabled,
            ));
        }
        if let Some(status) = self.control(PASTE_STATUS) {
            status.setStringValue(&tr(if system::can_paste() {
                "Automatic paste is allowed"
            } else {
                "Automatic paste needs Accessibility access"
            }));
        }
    }

    pub fn change(&self, owner: &Controller, sender: &NSControl) {
        let mut settings = owner.ivars().settings.get();
        let tag = sender.tag();
        let on = || sender.integerValue() == NSControlStateValueOn;
        let index = || {
            sender
                .downcast_ref::<NSPopUpButton>()
                .map_or(0, |b| b.indexOfSelectedItem() as usize)
        };
        match tag {
            SAVE => settings.save = [Save::Never, Save::OnExit, Save::AfterEachClip][index()],
            CAPACITY
            | POLL_INTERVAL
            | PASTE_DELAY
            | PREVIEW_DELAY
            | PAGE_STEP
            | TEXT_LIMIT
            | STEP..VALUE => {
                self.change_number(sender, &mut settings);
            }
            SKIP_CONSECUTIVE => settings.skip_consecutive = on(),
            DEDUPLICATE => {
                settings.deduplicate = on();
                if let Some(check) = self.button(SKIP_CONSECUTIVE) {
                    check.setEnabled(!on());
                    check.setState(isize::from(on() || settings.skip_consecutive));
                }
            }
            PROMOTE => settings.promote = on(),
            LOGIN => {
                if let Err(message) = system::set_login(on()) {
                    let alert = NSAlert::new(owner.mtm());
                    alert.setMessageText(&tr("Could not change login settings"));
                    alert.setInformativeText(&NSString::from_str(&message));
                    alert.runModal();
                }
                self.refresh_access();
            }
            ACCESS => system::open_accessibility(),
            REMINDER => settings.suppress_accessibility = !on(),
            ICON => settings.icon = index(),
            MENU_ICONS => settings.menu_icons = on(),
            MENU_PASTES => settings.menu_pastes = on(),
            MENU_DELETE => settings.menu_delete = on(),
            CONFIRM_CLEAR => settings.confirm_clear = on(),
            FOCUS_SEARCH => settings.focus_search = on(),
            RESET_SEARCH => settings.reset_search = on(),
            CASE_SENSITIVE => settings.case_sensitive = on(),
            STICKY => settings.sticky = on(),
            WRAP => settings.wrap = on(),
            DOUBLE_CLICK => settings.double_click = on(),
            SCROLL => settings.scroll_navigation = on(),
            DIGITS => settings.number_navigation = on(),
            SHORTCUT_NAVIGATION => settings.shortcut_navigation = on(),
            IMAGES => settings.show_images = on(),
            RECORD | CLEAR | RECORD_DELETE | RESET_DELETE => {
                return self.recorder_action(owner, tag);
            }
            SOURCE => {
                settings.show_source = on();
                for subtag in [SOURCE_ICON, TIME] {
                    if let Some(check) = self.button(subtag) {
                        check.setEnabled(on());
                    }
                }
            }
            SOURCE_ICON => settings.show_source_icon = on(),
            TIME => settings.show_time = on(),
            INDEX => settings.show_index = on(),
            OPACITY | PANEL_WIDTH | PANEL_HEIGHT | MENU_WIDTH | FONT_SIZE => {
                let value = sender.doubleValue();
                match tag {
                    OPACITY => settings.opacity = value,
                    PANEL_WIDTH => settings.width = value.round(),
                    PANEL_HEIGHT => settings.height = value.round(),
                    MENU_WIDTH => settings.menu_width = value.round(),
                    _ => settings.font_size = value.round(),
                }
                if let Some(field) = self.control(VALUE + tag) {
                    field.setStringValue(&NSString::from_str(&slider_value(tag, value)));
                }
            }
            _ => return,
        }
        owner.apply(settings);
    }
}

fn slider_value(tag: isize, value: f64) -> String {
    if tag == OPACITY {
        format!("{:.0}%", value * 100.)
    } else {
        format!("{value:.0} {}", tr("pt"))
    }
}
