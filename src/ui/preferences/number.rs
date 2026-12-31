//! Numeric fields accept typing and use native steppers for small adjustments.

use super::*;
use objc2_foundation::NSLocale;

fn value_text(tag: isize, s: &Settings) -> Retained<NSString> {
    let text = match tag {
        CAPACITY => s.capacity.to_string(),
        PAGE_STEP => s.page_step.to_string(),
        TEXT_LIMIT => s.text_limit.to_string(),
        _ => {
            let seconds = match tag {
                POLL_INTERVAL => s.poll_interval,
                PASTE_DELAY => s.paste_delay,
                _ => s.preview_delay,
            };
            let separator = NSLocale::currentLocale().decimalSeparator();
            format!("{seconds:.1}").replace('.', &separator.to_string())
        }
    };
    NSString::from_str(&text)
}

fn stepper_value(tag: isize, s: &Settings) -> f64 {
    match tag {
        CAPACITY => s.stepper_value() as f64,
        PAGE_STEP => s.page_step as f64,
        TEXT_LIMIT => s.text_limit as f64,
        POLL_INTERVAL => s.poll_interval,
        PASTE_DELAY => s.paste_delay,
        _ => s.preview_delay,
    }
}

impl Page<'_> {
    pub(super) fn number(&self, tag: isize, y: f64, settings: &Settings) {
        let (name, min, max, step, unit, hint) = match tag {
            CAPACITY => (
                "Remember",
                Settings::STEPPER_MIN as f64,
                Settings::STEPPER_MAX as f64,
                1.,
                "items",
                "Enter a positive number. The arrows wrap from 10 to 999. Reducing the limit discards the oldest items.",
            ),
            POLL_INTERVAL => (
                "Check clipboard",
                0.1,
                10.,
                0.1,
                "seconds",
                "Check for changes every 0.1 to 10 seconds. Longer intervals use less power but may miss quick copies.",
            ),
            PASTE_DELAY => (
                "Paste delay",
                0.,
                5.,
                0.1,
                "seconds",
                "Wait between 0 and 5 seconds before sending ⌘V to the original app.",
            ),
            PREVIEW_DELAY => (
                "Hover preview",
                0.,
                60.,
                0.1,
                "seconds · 0 turns it off",
                "Show the same card beside the hovered row after 0.1 to 60 seconds.",
            ),
            PAGE_STEP => (
                "Page Up / Down",
                1.,
                100.,
                1.,
                "items",
                "Move by 1 to 100 items at a time.",
            ),
            TEXT_LIMIT => (
                "Text preview",
                1.,
                100_000.,
                100.,
                "characters",
                "Limit the preview to 1–100,000 UTF-16 units. The clipboard and search always use the full text.",
            ),
            _ => return,
        };
        let mtm = self.owner.mtm();
        self.caption(name, y);
        let field = NSTextField::textFieldWithString(&value_text(tag, settings), mtm);
        field.setAlignment(NSTextAlignment::Right);
        field.setFrame(rect(page::X + 2., y + 1., 84., 23.));
        field.setAccessibilityLabel(Some(&tr(name)));
        if let Some(cell) = field.cell() {
            cell.setSendsActionOnEndEditing(true);
        }
        self.bind(&field, tag, hint);
        let stepper = NSStepper::new(mtm);
        stepper.setFrame(rect(page::X + 88., y - 1., 20., 27.));
        stepper.setMinValue(min);
        stepper.setMaxValue(max);
        stepper.setIncrement(step);
        stepper.setDoubleValue(stepper_value(tag, settings));
        stepper.setValueWraps(tag == CAPACITY);
        stepper.setAccessibilityLabel(Some(&tr(name)));
        self.bind(&stepper, STEP + tag, hint);
        let items = label(mtm, unit, 13.);
        items.setFrame(rect(page::X + 116., y + 3., WIDTH - page::X - 130., 18.));
        items.setTextColor(Some(&NSColor::secondaryLabelColor()));
        self.view.addSubview(&items);
    }
}

impl Preferences {
    pub(super) fn change_number(&self, sender: &NSControl, settings: &mut Settings) {
        let tag = sender.tag() % STEP;
        let input = sender.stringValue().to_string();
        match tag {
            CAPACITY => settings.set_capacity(&input),
            PAGE_STEP | TEXT_LIMIT => {
                if let Ok(count) = input.trim().parse() {
                    if tag == PAGE_STEP {
                        settings.page_step = count;
                    } else {
                        settings.text_limit = count;
                    }
                }
            }
            _ => {
                let seconds = if sender.tag() >= STEP {
                    Some(sender.doubleValue())
                } else {
                    input.trim().replace(',', ".").parse::<f64>().ok()
                };
                if let Some(value) = seconds.filter(|value| value.is_finite()) {
                    match tag {
                        POLL_INTERVAL => settings.poll_interval = value,
                        PASTE_DELAY => settings.paste_delay = value,
                        _ => settings.preview_delay = value,
                    }
                }
            }
        }
        settings.normalize();
        if let Some(field) = self.control(tag) {
            field.setStringValue(&value_text(tag, settings));
        }
        if let Some(stepper) = self.control(STEP + tag) {
            stepper.setDoubleValue(stepper_value(tag, settings));
        }
    }
}
