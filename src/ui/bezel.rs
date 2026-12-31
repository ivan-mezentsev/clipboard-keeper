use super::window::{background, content_label, label, panel, rect, screen, tr};
use crate::{history::History, platform::image::thumbnail, settings::Settings};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::*;
use objc2_foundation::{NSDate, NSDateFormatter, NSRect, NSSize, NSString, ns_string};

pub struct Bezel {
    pub panel: Retained<NSPanel>,
    tint: Retained<NSView>,
    text: Retained<NSTextField>,
    image: Retained<NSImageView>,
    index: Retained<NSTextField>,
    icon: Retained<NSImageView>,
    app: Retained<NSTextField>,
    time: Retained<NSTextField>,
    formatter: Retained<NSDateFormatter>,
}

impl Bezel {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let panel = panel(mtm, false);
        // SAFETY: AppKit exports this immutable appearance name on macOS 10.14+.
        panel.setAppearance(
            NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
        );
        let background = background(&panel, NSVisualEffectMaterial::HUDWindow, 22.);
        let tint = NSView::new(mtm);
        tint.setWantsLayer(true);
        background.addSubview(&tint);

        let text = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        text.setFont(Some(&NSFont::systemFontOfSize(16.)));
        text.setTextColor(Some(&NSColor::whiteColor()));
        text.setLineBreakMode(NSLineBreakMode::ByCharWrapping);
        text.setSelectable(false);
        text.setClipsToBounds(true);
        let image = NSImageView::new(mtm);
        image.setImageScaling(NSImageScaling::ScaleProportionallyDown);
        let index = label(mtm, "", 13.);
        index.setAlignment(NSTextAlignment::Center);
        let icon = NSImageView::new(mtm);
        let app = label(mtm, "", 14.);
        let time = label(mtm, "", 12.);
        time.setAlignment(NSTextAlignment::Right);
        for field in [&app, &time, &index] {
            field.setTextColor(Some(&NSColor::colorWithWhite_alpha(1., 0.86)));
            tint.addSubview(field);
        }
        tint.addSubview(&icon);
        tint.addSubview(&image);
        tint.addSubview(&text);

        let formatter = NSDateFormatter::new();
        formatter.setLocalizedDateFormatFromTemplate(ns_string!("EEE MMM d jmm"));
        Self {
            panel,
            tint,
            text,
            image,
            index,
            icon,
            app,
            time,
            formatter,
        }
    }

    pub fn update(&self, history: &History, settings: Settings) {
        let screen = screen(self.panel.mtm());
        let w = settings.width.min(screen.size.width);
        let h = settings.height.min(screen.size.height);
        self.panel.setIgnoresMouseEvents(false);
        self.render(
            history,
            history.cursor(),
            settings,
            rect(
                screen.origin.x + ((screen.size.width - w) / 2.).round(),
                screen.origin.y + ((screen.size.height - h) / 2.).round(),
                w,
                h,
            ),
        );
    }

    /// Use the same panel and rendering as the keyboard bezel. Only the menu
    /// stays key, and the history's keyboard cursor remains untouched.
    pub fn preview(
        &self,
        history: &History,
        index: usize,
        settings: Settings,
        menu: &NSPanel,
        row: NSRect,
    ) {
        let area = menu
            .screen()
            .map_or_else(|| screen(menu.mtm()), |s| s.visibleFrame());
        let Some(frame) = preview_frame(area, menu.frame(), row, settings) else {
            return;
        };
        self.panel.setIgnoresMouseEvents(true);
        self.render(history, index, settings, frame);
        self.panel.orderFront(None);
    }

    fn render(&self, history: &History, pos: usize, settings: Settings, frame: NSRect) {
        self.panel.setFrame_display(frame, false);
        let w = frame.size.width;
        let h = frame.size.height;
        self.text
            .setFont(Some(&NSFont::systemFontOfSize(settings.font_size)));
        self.tint.setFrame(rect(0., 0., w, h));
        if let Some(layer) = self.tint.layer() {
            layer.setBackgroundColor(Some(
                &NSColor::colorWithWhite_alpha(0.02, settings.opacity).CGColor(),
            ));
        }
        let count = history.entries().len();
        let clip = history.entries().get(pos);
        let caption = clip.map_or_else(
            || tr("Empty").to_string(),
            |_| format!("{} {} {}", pos + 1, tr("of"), count),
        );
        self.index.setHidden(clip.is_some() && !settings.show_index);
        self.index.setStringValue(&NSString::from_str(&caption));
        self.index.setFrame(rect(
            0.,
            if clip.is_none() { h / 2. - 9. } else { 12. },
            w,
            18.,
        ));
        let source = clip.map(|c| &c.source).filter(|_| settings.show_source);
        let app = source.and_then(|s| s.name.as_deref()).unwrap_or("");
        let icon = source
            .filter(|_| settings.show_source_icon)
            .and_then(|s| s.path.as_ref())
            .map(|p| NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(p)));
        let date = source
            .filter(|_| settings.show_time)
            .and_then(|s| s.time)
            .map(|t| {
                self.formatter
                    .stringFromDate(&NSDate::dateWithTimeIntervalSince1970(t as f64))
            });
        self.icon.setImage(icon.as_deref());
        self.app.setStringValue(&NSString::from_str(app));
        self.time
            .setStringValue(date.as_deref().unwrap_or(ns_string!("")));

        let narrow = w < 360. && date.is_some() && !app.is_empty();
        let header = if icon.is_none() && date.is_none() && app.is_empty() {
            0.
        } else if narrow {
            58.
        } else {
            44.
        };
        let left = if icon.is_some() { 52. } else { 18. };
        let date_width = if app.is_empty() || narrow {
            w - left - 18.
        } else if date.is_some() {
            (w * 0.49).min(220.)
        } else {
            0.
        };
        self.icon.setFrame(rect(18., h - 40., 26., 26.));
        self.app.setFrame(rect(
            left,
            h - 37.,
            w - left - 18. - if narrow { 0. } else { date_width },
            20.,
        ));
        self.time.setAlignment(if narrow || app.is_empty() {
            NSTextAlignment::Left
        } else {
            NSTextAlignment::Right
        });
        self.time.setFrame(rect(
            w - 18. - date_width,
            h - if narrow { 53. } else { 36. },
            date_width,
            17.,
        ));
        let bottom = if settings.show_index { 40. } else { 18. };
        let content = rect(18., bottom, w - 36., (h - header - bottom - 18.).max(0.));
        self.text.setFrame(content);
        self.image.setFrame(content);
        let preview = clip
            .filter(|_| settings.show_images)
            .and_then(|c| c.image())
            .and_then(|format| {
                let points = content.size.width.max(content.size.height);
                let limit = (points * self.panel.backingScaleFactor()).ceil() as usize;
                let image = thumbnail(format, limit)?;
                Some(NSImage::initWithCGImage_size(
                    NSImage::alloc(),
                    &image,
                    NSSize::ZERO,
                ))
            });
        self.image.setImage(preview.as_deref());
        let text = clip
            .filter(|_| preview.is_none())
            .map(|c| content_label(c, c.preview(settings.text_limit).as_deref()));
        self.text
            .setStringValue(text.as_deref().unwrap_or(ns_string!("")));
        self.panel.displayIfNeeded();
    }

    pub fn hide(&self) {
        self.panel.orderOut(None);
        self.panel.setIgnoresMouseEvents(false);
        self.image.setImage(None);
        self.icon.setImage(None);
        self.text.setStringValue(ns_string!(""));
        self.app.setStringValue(ns_string!(""));
        self.time.setStringValue(ns_string!(""));
    }
}

fn preview_frame(area: NSRect, menu: NSRect, row: NSRect, settings: Settings) -> Option<NSRect> {
    const GAP: f64 = 6.;
    let left = menu.origin.x - area.origin.x - 2. * GAP;
    let right = area.origin.x + area.size.width - menu.origin.x - menu.size.width - 2. * GAP;
    let use_left = left >= 200. || left >= right;
    let w = settings.width.min(if use_left { left } else { right });
    let h = settings.height.min(area.size.height - 2. * GAP);
    if w < 150. || h < 150. {
        return None;
    }
    let x = if use_left {
        menu.origin.x - GAP - w
    } else {
        menu.origin.x + menu.size.width + GAP
    };
    let y = (row.origin.y + (row.size.height - h) / 2.).round().clamp(
        area.origin.y + GAP,
        area.origin.y + area.size.height - h - GAP,
    );
    Some(rect(x, y, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_is_aligned_to_the_row_and_stays_inside_the_menu_screen() {
        let area = rect(-1440., 30., 1440., 850.);
        let menu = rect(-400., 100., 370., 750.);
        for (y, expected) in [(40., 36.), (487., 340.), (825., 554.)] {
            let frame =
                preview_frame(area, menu, rect(-396., y, 362., 26.), Settings::default()).unwrap();
            assert_eq!(frame, rect(-906., expected, 500., 320.));
        }
        let edge = rect(-1420., 120., 370., 630.);
        let right = preview_frame(
            area,
            edge,
            rect(-1416., 300., 362., 26.),
            Settings::default(),
        )
        .unwrap();
        assert_eq!(right.origin.x, -1044.);
        let small = rect(-1180., 120., 370., 630.);
        let frame = preview_frame(area, small, edge, Settings::default()).unwrap();
        assert_eq!(frame.size.width, 248.);
        assert!(frame.origin.x + frame.size.width < small.origin.x);
    }
}
