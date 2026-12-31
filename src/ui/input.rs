use super::{Controller, Surface};
use crate::{
    history::Move,
    settings::{Settings, Shortcut},
    storage::Change,
};
use block2::RcBlock;
use objc2::{DefinedClass, MainThreadOnly, Message};
use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType};
use std::ptr::{self, NonNull};

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Move(Move),
    Delete,
    Paste,
    Copy,
    Dismiss,
    Settings,
}

fn bezel_key(code: u16, modifiers: usize, function: bool, settings: &Settings) -> Option<Action> {
    use Move::*;
    if settings.shortcut_navigation && settings.shortcut.is_some_and(|key| key.key == code) {
        return Some(Action::Move(if modifiers & Shortcut::SHIFT != 0 {
            Newer
        } else {
            Older
        }));
    }
    Some(match code {
        53 => Action::Dismiss,
        36 if function => Action::Copy,
        76 => Action::Copy,
        36 => Action::Paste,
        51 => Action::Delete,
        43 if modifiers & Shortcut::COMMAND != 0 => Action::Settings,
        123 | 126 => Action::Move(Newer),
        124 | 125 => Action::Move(Older),
        115 => Action::Move(First),
        119 => Action::Move(Last),
        116 => Action::Move(PageUp(settings.page_step)),
        121 => Action::Move(PageDown(settings.page_step)),
        _ if settings.number_navigation => {
            let digit = [18, 19, 20, 21, 23, 22, 26, 28, 25, 29]
                .iter()
                .position(|&n| code == n)
                .or_else(|| {
                    [83, 84, 85, 86, 87, 88, 89, 91, 92, 82]
                        .iter()
                        .position(|&n| code == n)
                })?;
            Action::Move(Index(digit))
        }
        _ => return None,
    })
}

impl Controller {
    pub(super) fn install_monitor(&self) {
        let controller = self.retain();
        let block = RcBlock::new(move |event: NonNull<NSEvent>| {
            // SAFETY: NSEvent guarantees a live event for this synchronous callback.
            if controller.local_event(unsafe { event.as_ref() }) {
                ptr::null_mut()
            } else {
                event.as_ptr()
            }
        });
        let mask = NSEventMask::KeyDown
            | NSEventMask::FlagsChanged
            | NSEventMask::ScrollWheel
            | NSEventMask::MouseMoved
            | NSEventMask::LeftMouseUp;
        // SAFETY: A local event monitor is always invoked on the main thread.
        let token = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
        if let Some(token) = token {
            self.ivars().monitor.get_or_init(|| token);
        }
    }

    /// Recover a missing FlagsChanged event after opening the panel. The same
    /// check on the existing timer handles lost events during navigation.
    pub(super) fn check_release(&self) {
        let state = self.ivars();
        if state.active.get() == Surface::Bezel
            && !state.settings.get().sticky
            && NSEvent::modifierFlags_class().bits() & Shortcut::MASK == 0
        {
            let cursor = state.history.borrow().cursor();
            self.use_clip(cursor, true);
        }
    }

    pub(super) fn local_event(&self, event: &NSEvent) -> bool {
        let state = self.ivars();
        let kind = event.r#type();
        let flags = event.modifierFlags();
        let modifiers = flags.bits() & Shortcut::MASK;
        match state.active.get() {
            Surface::None => {
                if let Some(prefs) = state.preferences.get()
                    && prefs.window.isVisible()
                    && (prefs.window.isKeyWindow()
                        || event.windowNumber() == prefs.window.windowNumber())
                {
                    if prefs.is_recording() {
                        return prefs.record(self, event, modifiers);
                    }
                    if kind == NSEventType::KeyDown && event.keyCode() == 53 && modifiers == 0 {
                        prefs.window.makeFirstResponder(None);
                        prefs.window.performClose(None);
                        return true;
                    }
                }
                false
            }
            Surface::Menu if kind == NSEventType::KeyDown => {
                self.stop_menu_hover();
                let settings = state.settings.get();
                let key = Shortcut {
                    key: event.keyCode(),
                    modifiers,
                };
                if settings.menu_delete
                    && key == settings.delete_shortcut
                    && self.menu().table.selectedRow() >= 0
                    && (modifiers != 0
                        || self.menu().search.stringValue().length() == 0
                        || self.menu().search.currentEditor().is_none())
                {
                    // A held key must not silently erase the rest of the list.
                    if !event.isARepeat() {
                        self.delete_menu_selection();
                    }
                    return true;
                }
                match event.keyCode() {
                    53 => self.dismiss(),
                    125 => self.menu().move_selection(1),
                    126 => self.menu().move_selection(-1),
                    36 | 76 => self.choose_row(self.menu().table.selectedRow().max(0)),
                    3 if modifiers == Shortcut::COMMAND => self.menu().focus_search(),
                    43 if modifiers == Shortcut::COMMAND => self.show_preferences(),
                    12 if modifiers == Shortcut::COMMAND => {
                        NSApplication::sharedApplication(self.mtm()).terminate(None);
                    }
                    _ => return false,
                }
                true
            }
            Surface::Menu => {
                if kind == NSEventType::MouseMoved {
                    self.track_menu(event);
                }
                false
            }
            Surface::Bezel => {
                let settings = state.settings.get();
                let action = match kind {
                    NSEventType::KeyDown => bezel_key(
                        event.keyCode(),
                        modifiers,
                        flags.contains(NSEventModifierFlags::Function),
                        &settings,
                    ),
                    NSEventType::FlagsChanged if modifiers == 0 && !settings.sticky => {
                        Some(Action::Paste)
                    }
                    NSEventType::LeftMouseUp
                        if settings.double_click
                            && event.clickCount() == 2
                            && event.windowNumber() == self.bezel().panel.windowNumber() =>
                    {
                        Some(Action::Paste)
                    }
                    NSEventType::ScrollWheel
                        if settings.scroll_navigation && event.deltaY() > 0. =>
                    {
                        Some(Action::Move(Move::Newer))
                    }
                    NSEventType::ScrollWheel
                        if settings.scroll_navigation && event.deltaY() < 0. =>
                    {
                        Some(Action::Move(Move::Older))
                    }
                    _ => return false,
                };
                match action {
                    Some(Action::Move(direction)) => self.navigate(direction),
                    Some(Action::Delete) => {
                        if state.history.borrow_mut().delete() {
                            self.changed(Change::Edited);
                        }
                    }
                    Some(Action::Paste | Action::Copy) => {
                        let cursor = state.history.borrow().cursor();
                        self.use_clip(cursor, action == Some(Action::Paste));
                    }
                    Some(Action::Dismiss) => self.dismiss(),
                    Some(Action::Settings) => self.show_preferences(),
                    None => {}
                }
                true
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn card_navigation_options_apply_only_to_their_assigned_keys() {
        let settings = Settings {
            number_navigation: false,
            shortcut_navigation: false,
            page_step: 7,
            ..Settings::default()
        };
        assert_eq!(bezel_key(29, 0, false, &settings), None);
        assert_eq!(bezel_key(83, 0, false, &settings), None);
        assert_eq!(bezel_key(9, 0, false, &settings), None);
        assert_eq!(
            bezel_key(116, 0, true, &settings),
            Some(Action::Move(Move::PageUp(7)))
        );
        assert_eq!(
            bezel_key(121, 0, true, &settings),
            Some(Action::Move(Move::PageDown(7)))
        );
        assert_eq!(bezel_key(53, 0, false, &settings), Some(Action::Dismiss));
    }

    #[test]
    fn keyboard_precedence_and_non_commands() {
        let settings = Settings::default();
        let custom = Settings {
            shortcut: Some(Shortcut {
                key: 51,
                modifiers: Shortcut::OPTION,
            }),
            ..settings
        };
        assert_eq!(
            bezel_key(51, Shortcut::SHIFT, false, &custom),
            Some(Action::Move(Move::Newer))
        );
        assert_eq!(
            bezel_key(51, 0, false, &custom),
            Some(Action::Move(Move::Older))
        );
        assert_eq!(bezel_key(51, 0, false, &settings), Some(Action::Delete));
        assert_eq!(bezel_key(117, 0, true, &settings), None);
        assert_eq!(bezel_key(36, 0, true, &settings), Some(Action::Copy));
        assert_eq!(bezel_key(36, 0, false, &settings), Some(Action::Paste));
        assert_eq!(bezel_key(76, 0, false, &settings), Some(Action::Copy));
        assert_eq!(
            bezel_key(29, 0, false, &settings),
            Some(Action::Move(Move::Index(9)))
        );
        assert_eq!(
            bezel_key(43, Shortcut::COMMAND, false, &settings),
            Some(Action::Settings)
        );
    }
}
