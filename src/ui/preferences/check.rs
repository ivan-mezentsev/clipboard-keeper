use super::*;

impl Preferences {
    pub(in crate::ui) fn check_labels(&self) {
        for view in self.window.contentView().unwrap().subviews().iter() {
            if let Some(label) = view.downcast_ref::<NSTextField>()
                && !label.isEditable()
                && let Some(cell) = label.cell()
                && !cell.wraps()
            {
                assert!(
                    cell.cellSize().width <= label.frame().size.width,
                    "Clipped settings label: {}",
                    label.stringValue()
                );
            }
        }
    }

    pub(in crate::ui) fn check_controls(&self, owner: &Controller) {
        let settings = &owner.ivars().settings;
        let original = settings.get();
        self.select(owner, ns_string!("General"));
        assert!(!self.control(PASTE_STATUS).unwrap().stringValue().is_empty());
        for tag in [SAVE, CAPACITY, STEP + CAPACITY] {
            assert!(self.control(tag).unwrap().isEnabled());
        }
        let stepper = self.control(STEP + CAPACITY).unwrap();
        stepper.setIntegerValue(48);
        self.change(owner, &stepper);
        assert_eq!(settings.get().capacity, 48);
        let field = self.control(CAPACITY).unwrap();
        assert_eq!(field.integerValue(), 48);
        field.setStringValue(ns_string!("5000"));
        self.change(owner, &field);
        assert_eq!(stepper.integerValue(), 999);
        assert_eq!(settings.get().capacity, 5000);
        field.setIntegerValue(0);
        self.change(owner, &field);
        assert_eq!(field.integerValue(), 5000);
        field.setIntegerValue(3);
        self.change(owner, &field);
        assert_eq!(settings.get().capacity, 3);
        assert_eq!(stepper.integerValue(), 10);
        let click = |tag| {
            // SAFETY: A standard button action with no sender.
            unsafe { self.button(tag).unwrap().performClick(None) };
        };
        click(REMINDER);
        assert_ne!(
            settings.get().suppress_accessibility,
            original.suppress_accessibility
        );
        click(REMINDER);
        assert_eq!(
            settings.get().suppress_accessibility,
            original.suppress_accessibility
        );
        click(SKIP_CONSECUTIVE);
        click(PROMOTE);
        click(DEDUPLICATE);
        assert!(!self.button(SKIP_CONSECUTIVE).unwrap().isEnabled());
        let interval = self.control(POLL_INTERVAL).unwrap();
        interval.setStringValue(ns_string!("0,5"));
        self.change(owner, &interval);
        assert_eq!(settings.get().poll_interval, 0.5);
        assert_eq!(
            owner
                .ivars()
                .timer
                .borrow()
                .as_ref()
                .unwrap()
                .timeInterval(),
            0.5
        );
        self.select(owner, ns_string!("Menu"));
        click(MENU_PASTES);
        click(MENU_ICONS);
        click(MENU_DELETE);
        let delay = self.control(PREVIEW_DELAY).unwrap();
        let arrows = self.control(STEP + PREVIEW_DELAY).unwrap();
        assert_eq!(arrows.doubleValue(), 3.);
        for (input, expected) in [("0", 0.), ("3.15", 3.2), ("4,1", 4.1), ("NaN", 4.1)] {
            delay.setStringValue(&NSString::from_str(input));
            self.change(owner, &delay);
            assert_eq!(settings.get().preview_delay, expected);
            assert_eq!(arrows.doubleValue(), expected);
        }
        arrows.setDoubleValue(0.1);
        self.change(owner, &arrows);
        assert_eq!(settings.get().preview_delay, 0.1);
        self.select(owner, ns_string!("Card"));
        click(WRAP);
        click(STICKY);
        let s = settings.get();
        assert!(s.menu_pastes && s.promote && s.deduplicate && s.wrap && !s.sticky);
        assert!(!s.menu_icons && !s.menu_delete && !s.skip_consecutive);
        self.select(owner, ns_string!("Hotkeys"));
        assert_eq!(self.button(RECORD).unwrap().title().to_string(), "⇧⌘V");
        assert_eq!(
            self.button(RECORD_DELETE).unwrap().title().to_string(),
            "⇧⌫"
        );
        self.window.setAlphaValue(0.);
        self.window.makeKeyAndOrderFront(None);
        let key = |code, flags| {
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, objc2_foundation::NSPoint::ZERO, flags, 0., self.window.windowNumber(), None,
                ns_string!(""), ns_string!(""), false, code,
            ).unwrap();
            NSApplication::sharedApplication(owner.mtm()).sendEvent(&event);
        };
        click(RECORD);
        assert!(self.is_recording());
        key(53, NSEventModifierFlags::empty());
        assert!(!self.is_recording() && self.window.isVisible());
        assert_eq!(settings.get().shortcut, original.shortcut);
        click(RECORD_DELETE);
        key(
            9,
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
        );
        assert!(self.is_recording());
        assert_eq!(settings.get().delete_shortcut, Shortcut::MENU_DELETE);
        key(51, NSEventModifierFlags::Option);
        assert_eq!(
            settings.get().delete_shortcut,
            Shortcut {
                key: 51,
                modifiers: Shortcut::OPTION
            }
        );
        click(RESET_DELETE);
        assert_eq!(settings.get().delete_shortcut, Shortcut::MENU_DELETE);
        click(CLEAR);
        assert!(settings.get().shortcut.is_none());
        self.select(owner, ns_string!("General"));
        assert!(
            self.window
                .makeFirstResponder(Some(&*self.control(CAPACITY).unwrap()))
        );
        key(53, NSEventModifierFlags::empty());
        assert!(
            !self.window.isVisible(),
            "Esc closes settings with the field editor active"
        );
        self.select(owner, ns_string!("Appearance"));
        click(SOURCE);
        assert!(!self.button(SOURCE_ICON).unwrap().isEnabled());
        assert!(!self.button(TIME).unwrap().isEnabled());
        let slider = self.control(OPACITY).unwrap();
        slider.setDoubleValue(0.7);
        self.change(owner, &slider);
        assert_eq!(settings.get().opacity, 0.7);
        owner.apply(original);
    }
}
