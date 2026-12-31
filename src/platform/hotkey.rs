//! HIToolbox has a registration API for one global shortcut. It doesn't require
//! an event tap, a background key listener, or Input Monitoring permission.

use crate::settings::Shortcut;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSMenu};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, ns_string};
use std::{ffi::c_void, ptr};

type Handle = *mut c_void;
type Handler = unsafe extern "C" fn(Handle, Handle, Handle) -> i32;
type SymbolicKeys = NSArray<NSDictionary<NSString, NSNumber>>;

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}
#[repr(C)]
struct KeyId {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> Handle;
    fn InstallEventHandler(
        target: Handle,
        handler: Handler,
        count: u32,
        types: *const EventType,
        data: Handle,
        out: *mut Handle,
    ) -> i32;
    fn RemoveEventHandler(handler: Handle) -> i32;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: KeyId,
        target: Handle,
        options: u32,
        out: *mut Handle,
    ) -> i32;
    fn UnregisterEventHotKey(key: Handle) -> i32;
    fn CopySymbolicHotKeys(keys: *mut *mut SymbolicKeys) -> i32;
}

struct Callback(Box<dyn Fn()>);

unsafe extern "C" fn pressed(_: Handle, _: Handle, data: Handle) -> i32 {
    // SAFETY: Installed on the main thread for the lifetime of the boxed Callback.
    let callback = unsafe { &*data.cast::<Callback>() };
    (callback.0)();
    0
}

pub struct Hotkeys {
    mtm: MainThreadMarker,
    handler: Handle,
    _callback: Box<Callback>,
    current: Option<(Shortcut, Handle)>,
}

impl Hotkeys {
    pub fn new(mtm: MainThreadMarker, press: impl Fn() + 'static) -> Result<Self, &'static str> {
        let mut callback = Box::new(Callback(Box::new(press)));
        let mut handler = ptr::null_mut();
        let event = EventType {
            class: u32::from_be_bytes(*b"keyb"),
            kind: 5,
        };
        // SAFETY: Carbon copies the event type. The boxed callback stays at a
        // fixed address until we unregister the event handler in Drop.
        let status = unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                pressed,
                1,
                &event,
                ptr::from_mut(callback.as_mut()).cast(),
                &mut handler,
            )
        };
        if status != 0 {
            return Err("Could not install the macOS shortcut handler.");
        }
        Ok(Self {
            mtm,
            handler,
            _callback: callback,
            current: None,
        })
    }

    pub fn set(&mut self, shortcut: Option<Shortcut>) -> Result<(), &'static str> {
        if self.current.map(|(key, _)| key) == shortcut {
            return Ok(());
        }
        let next = if let Some(key) = shortcut {
            if !key.valid() {
                return Err("Hold ⌘, ⌥, ⌃ or ⇧ and press a key.");
            }
            check_conflict(self.mtm, key)?;
            let id = KeyId {
                signature: u32::from_be_bytes(*b"ClkP"),
                id: 1,
            };
            let mut handle = ptr::null_mut();
            // SAFETY: Main thread, valid output pointer, kEventHotKeyExclusive.
            let status = unsafe {
                RegisterEventHotKey(
                    key.key.into(),
                    carbon_flags(key.modifiers),
                    id,
                    GetApplicationEventTarget(),
                    1,
                    &mut handle,
                )
            };
            if status != 0 {
                return Err("This shortcut is unavailable. Try a different combination.");
            }
            Some((key, handle))
        } else {
            None
        };
        // New registration succeeded. A conflict leaves the old key in effect.
        self.unregister();
        self.current = next;
        Ok(())
    }

    fn unregister(&mut self) {
        if let Some((_, handle)) = self.current.take() {
            // SAFETY: Handle obtained from a successful registration, released once.
            unsafe {
                UnregisterEventHotKey(handle);
            }
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.unregister();
        // SAFETY: No further callbacks after removing the handler on this thread.
        unsafe {
            RemoveEventHandler(self.handler);
        }
    }
}

fn carbon_flags(flags: usize) -> u32 {
    [
        (Shortcut::COMMAND, 8),
        (Shortcut::SHIFT, 9),
        (Shortcut::OPTION, 11),
        (Shortcut::CONTROL, 12),
    ]
    .into_iter()
    .filter(|(mask, _)| flags & mask != 0)
    .map(|(_, bit)| 1 << bit)
    .sum()
}

pub fn check_conflict(mtm: MainThreadMarker, key: Shortcut) -> Result<(), &'static str> {
    if is_system_shortcut(key) {
        return Err("This shortcut is assigned in System Settings.");
    }
    if NSApplication::sharedApplication(mtm)
        .mainMenu()
        .is_some_and(|m| in_menu(&m, key))
    {
        return Err("This shortcut is used by an application menu command.");
    }
    Ok(())
}

fn is_system_shortcut(key: Shortcut) -> bool {
    let mut keys = ptr::null_mut();
    // SAFETY: CopySymbolicHotKeys returns an owned CFArray of CFDictionary
    // (toll-free bridged to NSArray and NSDictionary) containing numeric values.
    let keys = unsafe {
        if CopySymbolicHotKeys(&mut keys) != 0 {
            return false;
        }
        Retained::from_raw(keys)
    };
    keys.is_some_and(|keys| {
        keys.iter().any(|item| {
            item.objectForKey(ns_string!("kHISymbolicHotKeyEnabled"))
                .is_some_and(|n| n.boolValue())
                && item
                    .objectForKey(ns_string!("kHISymbolicHotKeyCode"))
                    .is_some_and(|n| n.unsignedIntegerValue() == key.key as usize)
                && item
                    .objectForKey(ns_string!("kHISymbolicHotKeyModifiers"))
                    .is_some_and(|n| n.unsignedIntValue() == carbon_flags(key.modifiers))
        })
    })
}

fn in_menu(menu: &NSMenu, shortcut: Shortcut) -> bool {
    menu.itemArray().iter().any(|item| {
        item.submenu()
            .is_some_and(|submenu| in_menu(&submenu, shortcut))
            || (item.keyEquivalentModifierMask().bits() & Shortcut::MASK == shortcut.modifiers
                && item
                    .keyEquivalent()
                    .to_string()
                    .eq_ignore_ascii_case(&key_name(shortcut.key)))
    })
}

pub fn modifier_label(flags: usize) -> String {
    [
        (Shortcut::CONTROL, '⌃'),
        (Shortcut::OPTION, '⌥'),
        (Shortcut::SHIFT, '⇧'),
        (Shortcut::COMMAND, '⌘'),
    ]
    .into_iter()
    .filter_map(|(mask, ch)| (flags & mask != 0).then_some(ch))
    .collect()
}

/// Physical ANSI key labels stay recognizable when switching input languages.
pub fn key_name(key: u16) -> String {
    const LABELS: [[&str; 8]; 16] = [
        ["A", "S", "D", "F", "H", "G", "Z", "X"],
        ["C", "V", "§", "B", "Q", "W", "E", "R"],
        ["Y", "T", "1", "2", "3", "4", "6", "5"],
        ["=", "9", "7", "-", "8", "0", "]", "O"],
        ["U", "[", "I", "P", "↩", "L", "J", "'"],
        ["K", ";", "\\", ",", "/", "N", "M", "."],
        ["⇥", "Space", "`", "⌫", "", "⎋", "", ""],
        ["", "", "", "", "", "", "", ""],
        [
            "F17", "Keypad .", "", "Keypad *", "", "Keypad +", "", "Clear",
        ],
        ["", "", "", "Keypad /", "⌤", "", "Keypad −", "F18"],
        [
            "F19", "Keypad =", "Keypad 0", "Keypad 1", "Keypad 2", "Keypad 3", "Keypad 4",
            "Keypad 5",
        ],
        [
            "Keypad 6", "Keypad 7", "F20", "Keypad 8", "Keypad 9", "¥", "_", "Keypad ,",
        ],
        ["F5", "F6", "F7", "F3", "F8", "F9", "", "F11"],
        ["", "F13", "F16", "F14", "", "F10", "", "F12"],
        ["", "F15", "Help", "↖", "⇞", "⌦", "F4", "↘"],
        ["F2", "⇟", "F1", "←", "→", "↓", "↑", ""],
    ];
    match LABELS.as_flattened().get(usize::from(key)) {
        Some(&s) if !s.is_empty() => s.into(),
        _ => format!("Key {key}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hotkey_flags() {
        let flags = Shortcut::COMMAND | Shortcut::SHIFT;
        assert_eq!(carbon_flags(flags), 0x300);
        assert_eq!(modifier_label(flags) + &key_name(9), "⇧⌘V");
        assert_eq!(carbon_flags(Shortcut::MASK), 0x1b00);
        assert!(
            !Shortcut {
                key: 9,
                modifiers: 0
            }
            .valid()
        );
    }
}
