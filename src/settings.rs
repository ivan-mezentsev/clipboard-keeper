use objc2_foundation::{NSData, NSUserDefaults, ns_string};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Save {
    Never,
    OnExit,
    AfterEachClip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub key: u16,
    pub modifiers: usize,
}

impl Shortcut {
    // NSEventModifierFlags, restricted to the four modifiers supported by Carbon.
    pub const SHIFT: usize = 1 << 17;
    pub const CONTROL: usize = 1 << 18;
    pub const OPTION: usize = 1 << 19;
    pub const COMMAND: usize = 1 << 20;
    pub const MASK: usize = Self::SHIFT | Self::CONTROL | Self::OPTION | Self::COMMAND;
    pub const MENU_DELETE: Self = Self {
        key: 51,
        modifiers: Self::SHIFT,
    };

    pub fn valid(self) -> bool {
        self.key < 128 && self.modifiers != 0 && self.modifiers & !Self::MASK == 0
    }

    pub fn valid_for_menu(self) -> bool {
        (self.valid() && self.key != 53) || (self.modifiers == 0 && matches!(self.key, 51 | 117))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    pub capacity: usize,
    pub skip_consecutive: bool,
    pub deduplicate: bool,
    pub promote: bool,
    pub poll_interval: f64,
    pub paste_delay: f64,
    pub confirm_clear: bool,
    pub menu_width: f64,
    pub menu_icons: bool,
    pub menu_pastes: bool,
    pub menu_delete: bool,
    pub delete_shortcut: Shortcut,
    pub preview_delay: f64,
    pub focus_search: bool,
    pub reset_search: bool,
    pub case_sensitive: bool,
    pub sticky: bool,
    pub wrap: bool,
    pub scroll_navigation: bool,
    pub number_navigation: bool,
    pub shortcut_navigation: bool,
    pub page_step: usize,
    pub double_click: bool,
    pub show_source: bool,
    pub show_source_icon: bool,
    pub show_time: bool,
    pub show_index: bool,
    pub show_images: bool,
    pub text_limit: usize,
    pub font_size: f64,
    pub opacity: f64,
    pub width: f64,
    pub height: f64,
    pub icon: usize,
    pub save: Save,
    pub shortcut: Option<Shortcut>,
    pub suppress_accessibility: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            capacity: 40,
            skip_consecutive: true,
            deduplicate: false,
            promote: false,
            poll_interval: 1.,
            paste_delay: 0.2,
            confirm_clear: true,
            menu_width: 370.,
            menu_icons: true,
            menu_pastes: true,
            menu_delete: true,
            delete_shortcut: Shortcut::MENU_DELETE,
            preview_delay: 3.,
            focus_search: true,
            reset_search: true,
            case_sensitive: false,
            sticky: false,
            wrap: false,
            scroll_navigation: true,
            number_navigation: true,
            shortcut_navigation: true,
            page_step: 10,
            double_click: true,
            show_source: true,
            show_source_icon: true,
            show_time: true,
            show_index: true,
            show_images: true,
            text_limit: 2_000,
            font_size: 16.,
            opacity: 0.25,
            width: 500.0,
            height: 320.0,
            icon: 0,
            save: Save::OnExit,
            shortcut: Some(Shortcut {
                key: 9,
                modifiers: Shortcut::COMMAND | Shortcut::SHIFT,
            }),
            suppress_accessibility: false,
        }
    }
}

impl Settings {
    // Only the stepper wraps within this range. Manual entry accepts other
    // positive values and the history never preallocates the requested limit.
    pub const STEPPER_MIN: usize = 10;
    pub const STEPPER_MAX: usize = 999;

    pub fn normalize(&mut self) {
        if self.capacity == 0 || self.capacity > isize::MAX as usize {
            self.capacity = Self::default().capacity;
        }
        let tenths = |n: f64| (n * 10.).round() / 10.;
        self.poll_interval = tenths(self.poll_interval).clamp(0.1, 10.);
        self.paste_delay = tenths(self.paste_delay).clamp(0., 5.);
        self.preview_delay = tenths(self.preview_delay).clamp(0., 60.);
        self.menu_width = self.menu_width.round().clamp(300., 900.);
        self.font_size = self.font_size.round().clamp(10., 32.);
        self.page_step = self.page_step.clamp(1, 100);
        self.text_limit = self.text_limit.clamp(1, 100_000);
        self.opacity = self.opacity.clamp(0.1, 0.9);
        self.width = self.width.max(200.);
        self.height = self.height.max(200.);
        self.icon = self.icon.min(3);
        self.shortcut = self.shortcut.filter(|shortcut| shortcut.valid());
        if !self.delete_shortcut.valid_for_menu() {
            self.delete_shortcut = Shortcut::MENU_DELETE;
        }
        if self.shortcut == Some(self.delete_shortcut) {
            self.menu_delete = false;
        }
    }

    pub fn stepper_value(&self) -> isize {
        self.capacity.clamp(Self::STEPPER_MIN, Self::STEPPER_MAX) as isize
    }

    pub fn set_capacity(&mut self, text: &str) {
        // NSTextField can add a narrow no-break space between digit groups.
        if let Ok(count) = text.replace(char::is_whitespace, "").parse::<isize>()
            && count > 0
        {
            self.capacity = count as usize;
        }
    }

    pub fn load(defaults: &NSUserDefaults) -> Self {
        defaults
            .dataForKey(ns_string!("Settings"))
            .map(|data| Self::decode(&data.to_vec()))
            .unwrap_or_default()
    }

    fn decode(bytes: &[u8]) -> Self {
        let mut s: Self = serde_json::from_slice(bytes).unwrap_or_default();
        s.normalize();
        s
    }

    pub fn persist(&self, defaults: &NSUserDefaults) {
        let data = NSData::with_bytes(&serde_json::to_vec(self).expect("settings are JSON values"));
        // SAFETY: NSData is an immutable property list value. No content or keys in Settings.
        unsafe { defaults.setObject_forKey(Some(&data), ns_string!("Settings")) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_are_normalized_on_load() {
        let settings = Settings {
            capacity: 2,
            shortcut: None,
            opacity: 1.1,
            ..Settings::default()
        };
        assert_eq!(
            Settings {
                opacity: 0.9,
                ..settings
            },
            Settings::decode(&serde_json::to_vec(&settings).unwrap())
        );
        assert_eq!(Settings::decode(b"bad settings"), Settings::default());
        assert_eq!(Settings::decode(br#"{"capacity":2}"#), Settings::default());
    }

    #[test]
    fn menu_deletion_cannot_override_the_global_shortcut() {
        let mut conflict = Settings {
            shortcut: Some(Shortcut::MENU_DELETE),
            ..Settings::default()
        };
        conflict.normalize();
        assert_eq!(conflict.shortcut, Some(Shortcut::MENU_DELETE));
        assert!(!conflict.menu_delete);
        let mut invalid = Settings {
            delete_shortcut: Shortcut {
                key: 9,
                modifiers: 0,
            },
            ..Settings::default()
        };
        invalid.normalize();
        assert_eq!(invalid.delete_shortcut, Shortcut::MENU_DELETE);
        for (key, modifiers, valid) in [
            (51, 0, true),
            (117, 0, true),
            (9, 0, false),
            (53, Shortcut::COMMAND, false),
            (51, Shortcut::SHIFT, true),
            (42, Shortcut::CONTROL, true),
            (51, 1, false),
        ] {
            assert_eq!(Shortcut { key, modifiers }.valid_for_menu(), valid);
        }
    }

    #[test]
    fn timing_values_are_bounded_rounded_and_persisted_in_tenths() {
        for (value, expected) in [
            (-0.1, 0.),
            (0., 0.),
            (0.05, 0.1),
            (2.39, 2.4),
            (3.01, 3.),
            (61., 60.),
        ] {
            let mut s = Settings {
                preview_delay: value,
                poll_interval: value,
                paste_delay: value,
                ..Settings::default()
            };
            s.normalize();
            assert_eq!(s.preview_delay, expected);
            assert_eq!(s.poll_interval, expected.clamp(0.1, 10.));
            assert_eq!(s.paste_delay, expected.min(5.));
            assert_eq!(Settings::decode(&serde_json::to_vec(&s).unwrap()), s);
        }
    }

    #[test]
    fn only_the_stepper_is_limited_to_10_through_999() {
        let mut settings = Settings::default();
        for (text, expected, stepper) in [
            (" 1 ", 1, 10),
            ("0", 1, 10),
            ("-9", 1, 10),
            ("40", 40, 40),
            ("5x", 40, 40),
            ("5\u{202f}000", 5000, 999),
            ("1001", 1001, 999),
            ("", 1001, 999),
        ] {
            settings.set_capacity(text);
            assert_eq!(settings.capacity, expected);
            assert_eq!(settings.stepper_value(), stepper);
            assert_eq!(
                Settings::decode(&serde_json::to_vec(&settings).unwrap()),
                settings
            );
        }
        settings.capacity = 0;
        settings.normalize();
        assert_eq!(settings.capacity, Settings::default().capacity);
    }
}
