//! The main shortcut is registered with macOS. Deletion is handled locally
//! only while the history menu has a selected row.

use super::*;
use crate::platform::hotkey::{check_conflict, key_name, modifier_label};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Binding {
    Global,
    Delete,
}

impl Binding {
    fn button(self) -> isize {
        match self {
            Self::Global => RECORD,
            Self::Delete => RECORD_DELETE,
        }
    }
}

pub(super) fn shortcut_label(key: Shortcut) -> Retained<NSString> {
    // Keep the physical key code or symbol intact in labels like "Keypad 1".
    let label = key_name(key.key);
    let (name, suffix) = label.split_at(label.find(' ').unwrap_or(label.len()));
    NSString::from_str(&format!(
        "{}{}{suffix}",
        modifier_label(key.modifiers),
        tr(name)
    ))
}

impl Preferences {
    pub fn is_recording(&self) -> bool {
        self.recording.get().is_some()
    }

    fn hint(&self, text: &str) {
        if let Some(field) = self.control(NOTICE) {
            field.setStringValue(&tr(text));
        }
    }

    pub(super) fn update_recorder(&self, owner: &Controller) {
        let state = owner.ivars();
        let s = state.settings.get();
        let active = self.recording.get();
        for (binding, key, action, title) in [
            (Binding::Global, s.shortcut, CLEAR, "Remove"),
            (
                Binding::Delete,
                Some(s.delete_shortcut),
                RESET_DELETE,
                "Default",
            ),
        ] {
            let recording = active == Some(binding);
            if let Some(field) = self.button(binding.button()) {
                let text = if recording {
                    tr("Press shortcut…")
                } else if let Some(k) = key {
                    shortcut_label(k)
                } else {
                    tr("Record Shortcut")
                };
                field.setTitle(&text);
            }
            if let Some(button) = self.button(action) {
                button.setTitle(&tr(if recording { "Cancel" } else { title }));
                if binding == Binding::Global {
                    button.setImage(
                        if recording {
                            None
                        } else {
                            symbol("xmark.circle")
                        }
                        .as_deref(),
                    );
                    button.setImagePosition(if recording {
                        NSCellImagePosition::NoImage
                    } else {
                        NSCellImagePosition::ImageLeading
                    });
                }
                button.setEnabled(
                    recording
                        || match binding {
                            Binding::Global => key.is_some(),
                            Binding::Delete => key != Some(Shortcut::MENU_DELETE),
                        },
                );
            }
        }
        self.hint(if active.is_some() {
            "Press a key with ⌘, ⌥, ⌃ or ⇧. Esc cancels."
        } else if s.shortcut == Some(s.delete_shortcut) {
            "Choose a different shortcut for deleting items before enabling it in Menu."
        } else if let Some(message) = state.shortcut_error.get() {
            message
        } else if s.menu_delete {
            "Click a shortcut to change it. Deletion only works in the history menu and skips confirmation."
        } else {
            "Deletion is off. Turn it on in Menu to use the shortcut."
        });
    }

    pub fn stop_recording(&self, owner: &Controller) {
        if self.recording.take().is_some() {
            self.update_recorder(owner);
        }
    }

    pub(super) fn recorder_action(&self, owner: &Controller, tag: isize) {
        let binding = match tag {
            RECORD | CLEAR => Binding::Global,
            _ => Binding::Delete,
        };
        if self.recording.get() == Some(binding) {
            self.stop_recording(owner);
        } else if matches!(tag, RECORD | RECORD_DELETE) {
            self.recording.set(Some(binding));
            self.update_recorder(owner);
        } else {
            self.assign(
                owner,
                binding,
                (tag == RESET_DELETE).then_some(Shortcut::MENU_DELETE),
            );
        }
    }

    fn assign(&self, owner: &Controller, binding: Binding, shortcut: Option<Shortcut>) {
        let state = owner.ivars();
        let mut settings = state.settings.get();
        let conflict = "Choose different shortcuts for opening the card and deleting an item.";
        match binding {
            Binding::Global => {
                if shortcut == Some(settings.delete_shortcut) && settings.menu_delete {
                    return self.hint(conflict);
                }
                let result = state
                    .hotkeys
                    .borrow_mut()
                    .as_mut()
                    .ok_or("The system shortcut handler is unavailable.")
                    .and_then(|manager| manager.set(shortcut));
                if let Err(message) = result {
                    return self.hint(message);
                }
                state.shortcut_error.set(None);
                settings.shortcut = shortcut;
            }
            Binding::Delete => {
                let Some(key) = shortcut.filter(|k| k.valid_for_menu()) else {
                    return self.hint("Hold ⌘, ⌥, ⌃ or ⇧ and press a key.");
                };
                if settings.shortcut == Some(key) {
                    return self.hint(conflict);
                }
                if let Err(message) = check_conflict(owner.mtm(), key) {
                    return self.hint(message);
                }
                settings.delete_shortcut = key;
            }
        }
        self.recording.set(None);
        owner.apply(settings);
        self.update_recorder(owner);
    }

    pub fn record(&self, owner: &Controller, event: &NSEvent, modifiers: usize) -> bool {
        let Some(binding) = self.recording.get() else {
            return false;
        };
        match event.r#type() {
            NSEventType::FlagsChanged => {
                let title = if modifiers == 0 {
                    tr("Press shortcut…")
                } else {
                    NSString::from_str(&modifier_label(modifiers))
                };
                if let Some(field) = self.button(binding.button()) {
                    field.setTitle(&title);
                }
            }
            NSEventType::KeyDown => {
                let key = event.keyCode();
                if modifiers == 0
                    && (key == 53 || (binding == Binding::Global && matches!(key, 51 | 117)))
                {
                    self.stop_recording(owner);
                } else if !event.isARepeat() {
                    self.assign(owner, binding, Some(Shortcut { key, modifiers }));
                }
            }
            _ => return false,
        }
        true
    }
}
