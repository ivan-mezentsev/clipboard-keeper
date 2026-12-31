mod bezel;
mod input;
mod menu;
mod preferences;
#[cfg(debug_assertions)]
mod smoke;
mod window;
#[cfg(debug_assertions)]
pub use smoke::check;

use self::{
    bezel::Bezel,
    menu::{Menu, Refresh},
    preferences::Preferences,
    window::tr,
};
use crate::{
    clip::Clip,
    history::{History, Move, Snapshot},
    platform::{clipboard::Clipboard, hotkey::Hotkeys, system},
    settings::Settings,
    storage::{Change, Storage},
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::*;
use objc2_foundation::{
    NSArray, NSNotification, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSTimer,
    NSUserDefaults,
};
use std::cell::{Cell, OnceCell, RefCell};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    None,
    Menu,
    Bezel,
}

struct App {
    settings: Cell<Settings>,
    defaults: Retained<NSUserDefaults>,
    history: RefCell<History>,
    storage: RefCell<Option<Storage>>,
    clipboard: Clipboard,
    pending: Cell<Option<isize>>,
    status: OnceCell<Retained<NSStatusItem>>,
    menu: OnceCell<Menu>,
    bezel: OnceCell<Bezel>,
    preferences: OnceCell<Preferences>,
    active: Cell<Surface>,
    target: Cell<Option<i32>>,
    monitor: OnceCell<Retained<AnyObject>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    hotkeys: RefCell<Option<Hotkeys>>,
    shortcut_error: Cell<Option<&'static str>>,
}

define_class!(
    // SAFETY: All controls and AppKit callbacks belong to the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = App]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSApplicationDelegate for Controller {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_launch(&self, _: &NSNotification) { self.start(); }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _: &NSNotification) { self.shutdown(); }

        #[unsafe(method(applicationDidResignActive:))]
        fn resigned(&self, _: &NSNotification) { self.dismiss(); }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn last_window_closed(&self, _: &NSApplication) -> bool { false }
    }

    unsafe impl NSWindowDelegate for Controller {
        #[unsafe(method(windowDidBecomeKey:))]
        fn became_key(&self, note: &NSNotification) {
            if let Some(prefs) = self.ivars().preferences.get()
                && let Some(window) = note.object().and_then(|o| o.downcast::<NSWindow>().ok())
                && window.windowNumber() == prefs.window.windowNumber()
            {
                prefs.refresh_access();
            }
        }

        #[unsafe(method(windowDidResignKey:))]
        fn resigned_key(&self, note: &NSNotification) {
            let Some(window) = note.object().and_then(|o| o.downcast::<NSWindow>().ok()) else {return};
            let state = self.ivars();
            let number = window.windowNumber();
            if let Some(prefs) = state.preferences.get()
                && number == prefs.window.windowNumber() {
                prefs.stop_recording(self);
            }
            let active = match state.active.get() {
                Surface::Menu => self.menu().panel.windowNumber(),
                Surface::Bezel => self.bezel().panel.windowNumber(),
                Surface::None => return,
            };
            if number == active { self.dismiss(); }
        }
    }

    unsafe impl NSControlTextEditingDelegate for Controller {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, _: &NSNotification) {
            if self.ivars().active.get() == Surface::Menu {
                self.refresh_menu(Refresh::Filter);
            }
        }
    }
    unsafe impl NSTextFieldDelegate for Controller {}
    unsafe impl NSSearchFieldDelegate for Controller {}

    unsafe impl NSTableViewDataSource for Controller {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn rows(&self, _: &NSTableView) -> isize {
            self.ivars().menu.get().map_or(0, Menu::len)
        }
    }

    unsafe impl NSTableViewDelegate for Controller {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn row(&self, _: &NSTableView, _: Option<&NSTableColumn>, row: isize) -> Option<Retained<NSView>> {
            self.ivars().menu.get().and_then(|menu| menu.row(&self.ivars().history.borrow(), row, self.ivars().settings.get().menu_icons))
        }
    }

    unsafe impl NSToolbarDelegate for Controller {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn toolbar_item(&self, _: &NSToolbar, id: &NSToolbarItemIdentifier, _: bool) -> Option<Retained<NSToolbarItem>> {
            preferences::toolbar_item(self, id)
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_items(&self, _: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> { preferences::identifiers() }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_items(&self, _: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> { preferences::identifiers() }

        #[unsafe(method_id(toolbarSelectableItemIdentifiers:))]
        fn selectable_items(&self, _: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> { preferences::identifiers() }
    }

    impl Controller {
        #[unsafe(method(poll:))]
        fn poll(&self, _: &NSTimer) {
            self.poll_clipboard();
            self.check_release();
        }

        #[unsafe(method(menuScrolled:))]
        fn menu_bounds_changed(&self, _: &NSNotification) {
            self.menu_scrolled();
        }

        #[unsafe(method(scrollMenu:))]
        fn scroll_menu(&self, sender: &NSButton) {
            self.menu().scroll_by(sender.tag());
        }

        #[unsafe(method(menuDwell:))]
        fn dwell(&self, _: &NSTimer) {
            self.menu_dwell();
        }

        #[unsafe(method(mouseEntered:))]
        fn menu_entered(&self, event: &NSEvent) {
            self.track_menu(event);
        }

        #[unsafe(method(mouseExited:))]
        fn menu_exited(&self, _: &NSEvent) {
            self.stop_menu_hover();
        }

        #[unsafe(method(toggleMenu:))]
        fn toggle_menu(&self, _: &AnyObject) {
            if self.ivars().active.get() == Surface::Menu { self.dismiss(); } else { self.show_menu(); }
        }

        #[unsafe(method(filter:))]
        fn filter(&self, _: &AnyObject) {
            if self.ivars().active.get() == Surface::Menu {
                self.refresh_menu(Refresh::Filter);
            }
        }

        #[unsafe(method(search:))]
        fn search(&self, _: &AnyObject) {
            if self.ivars().active.get() == Surface::Menu { self.menu().focus_search(); }
        }

        #[unsafe(method(choose:))]
        fn choose(&self, sender: &NSTableView) {
            self.choose_row(sender.clickedRow());
        }

        #[unsafe(method(clearAll:))]
        fn clear_all(&self, _: &AnyObject) { self.confirm_clear(); }

        #[unsafe(method(about:))]
        fn about(&self, _: &AnyObject) {
            self.dismiss();
            let app = NSApplication::sharedApplication(self.mtm());
            app.activate();
            app.orderFrontStandardAboutPanel(None);
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _: &AnyObject) { NSApplication::sharedApplication(self.mtm()).terminate(None); }

        #[unsafe(method(preferences:))]
        fn preferences(&self, _: &AnyObject) { self.show_preferences(); }

        #[unsafe(method(changeTab:))]
        fn change_tab(&self, item: &NSToolbarItem) {
            self.prefs().select(self, &item.itemIdentifier());
        }

        #[unsafe(method(changeSetting:))]
        fn change_setting(&self, sender: &NSControl) {
            self.prefs().change(self, sender);
        }
    }
);

impl Controller {
    fn new(
        mtm: MainThreadMarker,
        settings: Settings,
        entries: Snapshot,
        storage: Option<Storage>,
        clipboard: Clipboard,
        defaults: Retained<NSUserDefaults>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(App {
            settings: Cell::new(settings),
            defaults,
            history: RefCell::new(History::restore(entries, settings.capacity)),
            storage: RefCell::new(storage),
            clipboard,
            pending: Cell::new(None),
            status: OnceCell::new(),
            menu: OnceCell::new(),
            bezel: OnceCell::new(),
            preferences: OnceCell::new(),
            active: Cell::new(Surface::None),
            target: Cell::new(None),
            monitor: OnceCell::new(),
            timer: RefCell::default(),
            hotkeys: RefCell::new(None),
            shortcut_error: Cell::new(None),
        });
        // SAFETY: NSObject initializer for the controller allocated above.
        unsafe { msg_send![super(this), init] }
    }

    fn bind(&self, control: &NSControl, action: Sel) {
        // SAFETY: Callers supply a matching one-argument selector defined above.
        // The application delegate outlives all of its controls.
        unsafe {
            control.setTarget(Some(self));
            control.setAction(Some(action));
        }
    }

    fn start(&self) {
        let state = self.ivars();
        let settings = state.settings.get();
        NSApplication::sharedApplication(self.mtm()).setMainMenu(Some(&menu::main_menu(self)));
        state
            .status
            .get_or_init(|| menu::status_item(self, settings.icon));
        let controller = self.retain();
        match Hotkeys::new(self.mtm(), move || {
            controller.hotkey();
            // The user may already have released the modifiers by the time
            // AppKit has finished opening the panel for the first time.
            controller.check_release();
        }) {
            Ok(mut manager) => {
                state
                    .shortcut_error
                    .set(manager.set(settings.shortcut).err());
                state.hotkeys.replace(Some(manager));
            }
            Err(error) => state.shortcut_error.set(Some(error)),
        }
        self.install_monitor();
        self.set_poll_interval(settings.poll_interval);
        if !settings.suppress_accessibility {
            self.apply(Settings {
                suppress_accessibility: true,
                ..settings
            });
            if !system::can_paste() {
                self.explain_accessibility();
            }
        }
    }

    fn set_poll_interval(&self, seconds: f64) {
        let state = self.ivars();
        if let Some(timer) = state.timer.take() {
            timer.invalidate();
        }
        // SAFETY: poll: is implemented above. This main-run-loop timer is invalidated
        // before termination and runs in common modes, including menu tracking.
        let timer = unsafe {
            let timer = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                seconds,
                self,
                sel!(poll:),
                None,
                true,
            );
            timer.setTolerance(seconds * 0.1);
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        };
        state.timer.replace(Some(timer));
    }

    fn shutdown(&self) {
        let state = self.ivars();
        self.stop_menu_hover();
        if let Some(timer) = state.timer.take() {
            timer.invalidate();
        }
        if let Some(monitor) = state.monitor.get() {
            // SAFETY: Token returned by the single local event monitor below.
            unsafe { NSEvent::removeMonitor(monitor) };
        }
        state.hotkeys.take();
        if let Some(storage) = state.storage.take() {
            storage.update(
                state.settings.get().save,
                Change::Quit,
                state.history.borrow().entries(),
            );
            storage.finish();
        }
    }

    fn menu(&self) -> &Menu {
        self.ivars().menu.get_or_init(|| Menu::new(self))
    }

    fn bezel(&self) -> &Bezel {
        self.ivars().bezel.get_or_init(|| {
            let bezel = Bezel::new(self.mtm());
            bezel
                .panel
                .setDelegate(Some(ProtocolObject::from_ref(self)));
            bezel
        })
    }

    fn prefs(&self) -> &Preferences {
        self.ivars()
            .preferences
            .get_or_init(|| Preferences::new(self))
    }

    fn poll_clipboard(&self) {
        let state = self.ivars();
        if let Some(count) = state.clipboard.changed() {
            let controller = self.retain();
            state.pending.set(Some(count));
            state.clipboard.read(count, self.mtm(), move |clip| {
                if controller.ivars().pending.get() == Some(count) {
                    controller.add_clip(clip);
                }
            });
        }
    }

    fn add_clip(&self, clip: Clip) {
        let state = self.ivars();
        let settings = state.settings.get();
        if state.history.borrow_mut().add(
            clip,
            settings.capacity,
            settings.deduplicate,
            settings.skip_consecutive,
        ) {
            self.changed(Change::Edited);
        }
    }

    fn save_change(&self, change: Change) {
        let state = self.ivars();
        if let Some(storage) = state.storage.borrow().as_ref() {
            storage.update(
                state.settings.get().save,
                change,
                state.history.borrow().entries(),
            );
        }
    }

    fn refresh_menu(&self, refresh: Refresh) {
        self.stop_menu_hover();
        let state = self.ivars();
        self.menu()
            .refresh(&state.history.borrow(), &state.settings.get(), refresh);
    }

    fn changed(&self, change: Change) {
        self.save_change(change);
        let state = self.ivars();
        match state.active.get() {
            Surface::Menu => self.refresh_menu(Refresh::History),
            Surface::Bezel => self
                .bezel()
                .update(&state.history.borrow(), state.settings.get()),
            Surface::None => {}
        }
    }

    fn delete_menu_selection(&self) {
        let menu = self.menu();
        let row = menu.table.selectedRow();
        let Some(index) = menu.index(row) else { return };
        if self.ivars().history.borrow_mut().delete_at(index) {
            self.save_change(Change::Edited);
            self.refresh_menu(Refresh::Removed(row));
        }
    }

    fn apply(&self, mut settings: Settings) {
        settings.normalize();
        let state = self.ivars();
        let old = state.settings.replace(settings);
        if old == settings {
            return;
        }
        settings.persist(&state.defaults);
        if old.poll_interval != settings.poll_interval {
            self.set_poll_interval(settings.poll_interval);
        }
        if old.icon != settings.icon
            && let Some(status) = state.status.get()
        {
            menu::set_icon(status, settings.icon, self.mtm());
        }
        let trimmed = state.history.borrow_mut().resize(settings.capacity);
        if old.save != settings.save {
            self.changed(Change::ModeChanged);
        } else if trimmed {
            self.changed(Change::Edited);
        } else if state.active.get() == Surface::Bezel {
            self.bezel().update(&state.history.borrow(), settings);
        } else if state.active.get() == Surface::Menu {
            self.refresh_menu(Refresh::Filter);
        }
    }

    fn dismiss(&self) {
        match self.ivars().active.replace(Surface::None) {
            Surface::Menu => {
                self.stop_menu_hover();
                self.menu().hide();
            }
            Surface::Bezel => self.bezel().hide(),
            Surface::None => {}
        }
    }

    fn show_menu(&self) {
        self.dismiss();
        let state = self.ivars();
        state.target.set(system::frontmost_pid());
        state.active.set(Surface::Menu);
        self.menu().show(
            &state.history.borrow(),
            state.status.get().expect("status item installed"),
            &state.settings.get(),
        );
    }

    fn hotkey(&self) {
        if NSApplication::sharedApplication(self.mtm())
            .modalWindow()
            .is_some()
        {
            return;
        }
        let state = self.ivars();
        if let Some(prefs) = state.preferences.get()
            && prefs.is_recording()
        {
            prefs.stop_recording(self);
            return;
        }
        if state.active.get() == Surface::Bezel {
            if state.settings.get().shortcut_navigation {
                self.navigate(Move::Older);
            }
            return;
        }
        self.dismiss();
        state.target.set(system::frontmost_pid());
        state.active.set(Surface::Bezel);
        self.bezel()
            .update(&state.history.borrow(), state.settings.get());
        self.bezel().panel.makeKeyAndOrderFront(None);
    }

    fn navigate(&self, direction: Move) {
        let state = self.ivars();
        let settings = state.settings.get();
        if state
            .history
            .borrow_mut()
            .navigate(direction, settings.wrap)
        {
            self.bezel().update(&state.history.borrow(), settings);
        }
    }

    fn choose_row(&self, row: isize) {
        if let Some(index) = self.menu().index(row) {
            self.use_clip(index, self.ivars().settings.get().menu_pastes);
        }
    }

    fn use_clip(&self, index: usize, paste: bool) {
        let state = self.ivars();
        let entry = state.history.borrow().entries().get(index).cloned();
        self.dismiss();
        let Some(clip) = entry else { return };
        let Some(change) = state.clipboard.write(&clip) else {
            return;
        };
        if state.settings.get().promote && state.history.borrow_mut().promote(index) {
            self.changed(Change::Edited);
        }
        if paste
            && let Some(target) = state.target.get()
            && target != std::process::id() as i32
        {
            system::paste_after_hide(target, change, state.settings.get().paste_delay);
        }
    }

    fn show_preferences(&self) {
        self.dismiss();
        NSApplication::sharedApplication(self.mtm()).activate();
        self.prefs().show(self);
    }

    fn confirm_clear(&self) {
        self.dismiss();
        if !self.ivars().settings.get().confirm_clear {
            self.clear_history();
            return;
        }
        let mtm = self.mtm();
        NSApplication::sharedApplication(mtm).activate();
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&tr("Clear all clipboard history?"));
        alert.setInformativeText(&tr(
            "All entries will be removed. Your system clipboard will stay unchanged.",
        ));
        alert.addButtonWithTitle(&tr("Clear"));
        alert.addButtonWithTitle(&tr("Cancel"));
        if alert.runModal() == NSAlertFirstButtonReturn {
            self.clear_history();
        }
    }

    fn clear_history(&self) {
        // Skip both unobserved changes and results still on the reader queue.
        let state = self.ivars();
        state.clipboard.skip_current();
        state.pending.set(None);
        state.history.replace(History::default());
        self.changed(Change::Cleared);
    }

    fn explain_accessibility(&self) {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&tr("Allow automatic paste"));
        alert.setInformativeText(&tr("Allow Clipboard Keeper in Privacy & Security → Accessibility to paste with ⌘V. If needed, reopen Clipboard Keeper after enabling access. You can always paste manually."));
        alert.addButtonWithTitle(&tr("Open Accessibility Settings…"));
        alert.addButtonWithTitle(&tr("Continue Without Access"));
        if alert.runModal() == NSAlertFirstButtonReturn {
            system::open_accessibility();
        }
    }
}

pub fn run(
    mtm: MainThreadMarker,
    settings: Settings,
    entries: Snapshot,
    storage: Storage,
    defaults: Retained<NSUserDefaults>,
) {
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let controller = Controller::new(
        mtm,
        settings,
        entries,
        Some(storage),
        Clipboard::new(NSPasteboard::generalPasteboard()),
        defaults,
    );
    app.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    app.run();
}
