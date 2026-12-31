//! Layout and native controls for each settings tab.

use super::*;
use crate::ui::menu::icons;

pub(super) const X: f64 = 160.;

pub(super) struct Page<'a> {
    pub(super) owner: &'a Controller,
    pub(super) view: Retained<NSView>,
}

impl Page<'_> {
    pub(super) fn bind(&self, control: &NSControl, tag: isize, hint: &str) {
        control.setTag(tag);
        control.setToolTip(Some(&tr(hint)));
        self.owner.bind(control, sel!(changeSetting:));
        self.view.addSubview(control);
    }

    pub(super) fn caption(&self, title: &str, y: f64) {
        let field = label(self.owner.mtm(), title, 13.);
        field.setFrame(rect(10., y + 2., X - 20., 20.));
        field.setAlignment(NSTextAlignment::Right);
        self.view.addSubview(&field);
    }

    fn rule(&self, y: f64) {
        let rule = NSBox::initWithFrame(
            NSBox::alloc(self.owner.mtm()),
            rect(24., y, WIDTH - 48., 1.),
        );
        rule.setBoxType(NSBoxType::Separator);
        self.view.addSubview(&rule);
    }

    fn check(
        &self,
        tag: isize,
        y: f64,
        name: &str,
        checked: bool,
        hint: &str,
    ) -> Retained<NSButton> {
        // SAFETY: No target or action until bind installs changeSetting:.
        let button = unsafe {
            NSButton::checkboxWithTitle_target_action(&tr(name), None, None, self.owner.mtm())
        };
        button.setFrame(rect(X, y, WIDTH - X - 14., 24.));
        button.setState(isize::from(checked));
        self.bind(&button, tag, hint);
        button
    }

    fn popup(&self, tag: isize, y: f64, items: &[&str], index: usize, hint: &str) {
        let popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(self.owner.mtm()),
            rect(X - 1., y - 1., 245., 26.),
            false,
        );
        for (i, name) in items.iter().enumerate() {
            popup.addItemWithTitle(&tr(name));
            if tag == ICON
                && let Some(item) = popup.itemAtIndex(i as isize)
            {
                item.setImage(icons::status_icon(i, 16.).as_deref());
            }
        }
        popup.selectItemAtIndex(index as isize);
        self.bind(&popup, tag, hint);
    }

    fn slider(&self, tag: isize, title: &str, y: f64, range: (f64, f64), value: f64, ticks: isize) {
        self.caption(title, y);
        let mtm = self.owner.mtm();
        let slider = NSSlider::new(mtm);
        slider.setFrame(rect(X, y - 3., WIDTH - X - 100., 30.));
        slider.setMinValue(range.0);
        slider.setMaxValue(range.1);
        slider.setDoubleValue(value);
        slider.setNumberOfTickMarks(ticks);
        slider.setAllowsTickMarkValuesOnly(false);
        slider.setContinuous(true);
        slider.setAccessibilityLabel(Some(&tr(title)));
        self.bind(&slider, tag, title);
        let field = label(mtm, &slider_value(tag, slider.doubleValue()), 12.);
        field.setTag(VALUE + tag);
        field.setFrame(rect(WIDTH - 88., y + 3., 78., 19.));
        field.setTextColor(Some(&NSColor::secondaryLabelColor()));
        self.view.addSubview(&field);
    }

    pub(super) fn general(&self, s: Settings) {
        self.number(CAPACITY, 358., &s);
        self.caption("Save history", 324.);
        self.popup(
            SAVE,
            324.,
            &["Never", "On exit", "After each clip"],
            s.save as usize,
            "Saved history is encrypted using a key in your login keychain.",
        );
        let mtm = self.owner.mtm();
        self.check(
            DEDUPLICATE,
            292.,
            "Remove duplicates",
            s.deduplicate,
            "Compare all formats and bytes and keep the latest copy.",
        );
        self.check(
            SKIP_CONSECUTIVE,
            265.,
            "Skip consecutive duplicates",
            s.skip_consecutive || s.deduplicate,
            "Ignore a copy identical to the newest entry.",
        )
        .setEnabled(!s.deduplicate);
        self.check(
            PROMOTE,
            238.,
            "Move used items to the top",
            s.promote,
            "Also applies to copying without pasting.",
        );
        self.rule(225.);
        self.number(POLL_INTERVAL, 186., &s);
        self.number(PASTE_DELAY, 153., &s);
        self.rule(139.);
        self.caption("System", 103.);
        self.check(
            LOGIN,
            103.,
            "Launch at login",
            false,
            "Manage this app in Login Items in System Settings.",
        );
        self.check(
            REMINDER,
            76.,
            "Remind me about access at next launch",
            !s.suppress_accessibility,
            "Show the automatic paste instructions once if access is missing.",
        );
        let permission = label(mtm, "", 12.);
        permission.setTag(PASTE_STATUS);
        permission.setTextColor(Some(&NSColor::secondaryLabelColor()));
        permission.setFrame(rect(X, 49., WIDTH - X - 14., 18.));
        self.view.addSubview(&permission);
        let access = NSButton::new(mtm);
        access.setFrame(rect(X - 4., 13., 205., 32.));
        access.setTitle(&tr("Open Accessibility Settings…"));
        self.bind(
            &access,
            ACCESS,
            "Accessibility allows automatic paste with ⌘V.",
        );
    }

    pub(super) fn menu(&self, s: Settings) {
        self.caption("Menu bar icon", 355.);
        self.popup(
            ICON,
            355.,
            &icons::NAMES,
            s.icon,
            "Change the menu bar icon.",
        );
        self.slider(
            MENU_WIDTH,
            "Menu width",
            315.,
            (300., 900.),
            s.menu_width,
            31,
        );
        self.check(
            MENU_ICONS,
            279.,
            "Show app icons in the list",
            s.menu_icons,
            "Show the source app to the left of each item.",
        );
        self.number(PREVIEW_DELAY, 245., &s);
        self.rule(230.);
        self.caption("Selection", 193.);
        self.check(
            MENU_PASTES,
            193.,
            "Paste when selecting from the menu",
            s.menu_pastes,
            "When off, the item is only copied to the clipboard.",
        );
        let conflict = s.shortcut == Some(s.delete_shortcut);
        let delete = self.check(
            MENU_DELETE,
            166.,
            "Delete a row without confirmation",
            s.menu_delete,
            if conflict {
                "Choose a different shortcut in Hotkeys first."
            } else {
                "Use the deletion shortcut in Hotkeys. The system clipboard stays unchanged."
            },
        );
        delete.setEnabled(!conflict);
        delete.sizeToFit();
        let key = label(self.owner.mtm(), "", 13.);
        key.setStringValue(&recorder::shortcut_label(s.delete_shortcut));
        key.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let x = X + delete.frame().size.width + 10.;
        delete.setFrame(rect(X, 166., x - X - 10., 24.));
        key.setFrame(rect(x, 168., WIDTH - x - 12., 20.));
        self.view.addSubview(&key);
        self.check(
            CONFIRM_CLEAR,
            139.,
            "Ask before clearing history",
            s.confirm_clear,
            "The trash button clears all items, even while searching.",
        );
        self.rule(125.);
        self.caption("Search", 88.);
        self.check(
            FOCUS_SEARCH,
            88.,
            "Focus search when opening the menu",
            s.focus_search,
            "You can always focus the search field with ⌘F.",
        );
        self.check(
            RESET_SEARCH,
            61.,
            "Clear search on new copies",
            s.reset_search,
            "Deleting a matching item always keeps your search.",
        );
        self.check(
            CASE_SENSITIVE,
            34.,
            "Match case",
            s.case_sensitive,
            "Distinguish between uppercase and lowercase letters.",
        );
    }

    pub(super) fn card(&self, s: Settings) {
        self.caption("Selection", 291.);
        self.check(
            STICKY,
            291.,
            "Keep the card open after key release",
            s.sticky,
            "Press Return to paste. Escape cancels.",
        );
        self.check(
            DOUBLE_CLICK,
            264.,
            "Paste on double-click",
            s.double_click,
            "Double-click anywhere on the open card to paste.",
        );
        self.rule(250.);
        self.caption("Navigation", 214.);
        self.check(
            WRAP,
            214.,
            "Wrap around at the ends",
            s.wrap,
            "Step from the oldest item to the newest and back.",
        );
        self.check(
            SCROLL,
            187.,
            "Browse by scrolling",
            s.scroll_navigation,
            "Use the mouse wheel or the trackpad to switch items.",
        );
        self.check(
            DIGITS,
            160.,
            "Use 1–9 and 0 for the first ten items",
            s.number_navigation,
            "0 selects the tenth item.",
        );
        self.check(
            SHORTCUT_NAVIGATION,
            133.,
            "Repeat the shortcut to browse",
            s.shortcut_navigation,
            "Press the shortcut again to move to the next older item.",
        );
        self.number(PAGE_STEP, 100., &s);
        self.rule(85.);
        self.number(TEXT_LIMIT, 48., &s);
        self.check(
            IMAGES,
            18.,
            "Preview images",
            s.show_images,
            "When off, only the text or data description is shown.",
        );
    }

    pub(super) fn hotkeys(&self) {
        let mtm = self.owner.mtm();
        for (title, y, record, action, hint) in [
            (
                "Open card",
                183.,
                RECORD,
                CLEAR,
                "Clear the shortcut or cancel recording.",
            ),
            (
                "Delete in menu",
                145.,
                RECORD_DELETE,
                RESET_DELETE,
                "Restore ⇧⌫ or cancel recording.",
            ),
        ] {
            self.caption(title, y);
            for (tag, x, width, tip) in [
                (
                    record,
                    X - 4.,
                    211.,
                    "Click or press Space to record a shortcut.",
                ),
                (action, X + 207., 132., hint),
            ] {
                let button = NSButton::new(mtm);
                button.setFrame(rect(x, y - 4., width, 32.));
                self.bind(&button, tag, tip);
            }
        }
        let notice = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        notice.setFrame(rect(33., 86., WIDTH - 66., 44.));
        notice.setAlignment(NSTextAlignment::Center);
        notice.setTextColor(Some(&NSColor::secondaryLabelColor()));
        notice.setTag(NOTICE);
        self.view.addSubview(&notice);
        self.rule(80.);
        let help = NSTextField::wrappingLabelWithString(
            &tr(
                "In the card, use arrows to browse. Return pastes, Fn+Return copies, ⌫ deletes and Esc closes the card.",
            ),
            mtm,
        );
        help.setFrame(rect(33., 10., WIDTH - 66., 52.));
        help.setAlignment(NSTextAlignment::Center);
        self.view.addSubview(&help);
    }

    pub(super) fn appearance(&self, s: Settings) {
        let size = screen(self.owner.mtm()).size;
        self.slider(OPACITY, "Opacity", 295., (0.1, 0.9), s.opacity, 16);
        self.slider(
            PANEL_WIDTH,
            "Card width",
            253.,
            (200., size.width),
            s.width,
            50,
        );
        self.slider(
            PANEL_HEIGHT,
            "Card height",
            211.,
            (200., size.height),
            s.height,
            50,
        );
        self.slider(FONT_SIZE, "Text size", 169., (10., 32.), s.font_size, 23);
        self.rule(146.);
        self.caption("Card details", 110.);
        self.check(
            SOURCE,
            110.,
            "Show source header",
            s.show_source,
            "Hiding the header leaves more space for the preview.",
        );
        self.check(
            SOURCE_ICON,
            83.,
            "Show app icon",
            s.show_source_icon,
            "Display the icon next to the source name.",
        )
        .setEnabled(s.show_source);
        self.check(
            TIME,
            56.,
            "Show copy date and time",
            s.show_time,
            "Display the local timestamp of the copy.",
        )
        .setEnabled(s.show_source);
        self.check(
            INDEX,
            29.,
            "Show position in history",
            s.show_index,
            "Show the item number and total count under the preview.",
        );
    }
}
