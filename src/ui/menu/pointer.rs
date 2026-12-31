//! The open menu needs at most one timer, for either a pending preview or
//! scrolling while the user hovers over a chevron. Idle menus have no timer.
use super::{Controller, Menu, ROW, rect, symbol, tr};
use crate::ui::Surface;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, rc::Retained, sel};
use objc2_app_kit::*;
use objc2_foundation::{
    NSDate, NSNotificationCenter, NSPoint, NSPointInRect, NSRect, NSRunLoop, NSRunLoopCommonModes,
    NSTimer, ns_string,
};
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Outside,
    Row(isize),
    Arrow(isize),
}

pub(super) struct Pointer {
    up: Retained<NSButton>,
    down: Retained<NSButton>,
    hit: Cell<Hit>,
    point: Cell<NSPoint>,
    timer: RefCell<Option<Retained<NSTimer>>>,
}

impl Pointer {
    pub(super) fn new(owner: &Controller, scroll: &NSScrollView, content: &NSView) -> Self {
        let arrow = |direction, symbol_name: &str, title: &str| {
            let button = NSButton::new(owner.mtm());
            button.setTitle(ns_string!(""));
            button.setTag(direction);
            button.setBordered(false);
            button.setImage(symbol(symbol_name).as_deref());
            button.setImagePosition(NSCellImagePosition::ImageOnly);
            button.setImageScaling(NSImageScaling::ScaleProportionallyDown);
            button.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
            button.setAccessibilityLabel(Some(&tr(title)));
            owner.bind(&button, sel!(scrollMenu:));
            content.addSubview(&button);
            button
        };
        let clip = scroll.contentView();
        clip.setPostsBoundsChangedNotifications(true);
        // SAFETY: The controller owns the views, implements the mouse
        // tracking methods and observes only this scroll view's bounds.
        unsafe {
            let area = NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                NSTrackingAreaOptions::InVisibleRect
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::MouseEnteredAndExited,
                Some(owner),
                None,
            );
            content.addTrackingArea(&area);
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                owner,
                sel!(menuScrolled:),
                Some(NSViewBoundsDidChangeNotification),
                Some(&clip),
            );
        }
        Self {
            up: arrow(-1, "chevron.compact.up", "Scroll up"),
            down: arrow(1, "chevron.compact.down", "Scroll down"),
            hit: Cell::new(Hit::Outside),
            point: Cell::new(NSPoint::ZERO),
            timer: RefCell::default(),
        }
    }

    pub(super) fn layout(&self, list: NSRect, height: f64) {
        let frame = |y| rect(list.origin.x, y, list.size.width, height);
        self.up.setFrame(frame(list.origin.y + list.size.height));
        self.down.setFrame(frame(list.origin.y - height));
    }

    fn arm(&self, owner: &Controller, delay: f64, repeat: bool) {
        let interval = if repeat { 0.09 } else { delay };
        // SAFETY: menuDwell: accepts the NSTimer sender and runs only on the
        // main thread. Every transition away from a hit invalidates its timer.
        let timer = unsafe {
            let timer = NSTimer::initWithFireDate_interval_target_selector_userInfo_repeats(
                NSTimer::alloc(),
                &NSDate::dateWithTimeIntervalSinceNow(delay),
                interval,
                owner,
                sel!(menuDwell:),
                None,
                repeat,
            );
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        };
        self.timer.replace(Some(timer));
    }
}

impl Menu {
    fn hit(&self, point: NSPoint) -> Hit {
        for button in [&self.pointer.up, &self.pointer.down] {
            if !button.isHidden() && NSPointInRect(point, button.frame()) {
                return Hit::Arrow(button.tag());
            }
        }
        let local = self.table.convertPoint_fromView(point, None);
        if NSPointInRect(local, self.table.visibleRect()) {
            let row = self.table.rowAtPoint(local);
            if row >= 0 && row < self.len() {
                return Hit::Row(row);
            }
        }
        Hit::Outside
    }

    fn max_offset(&self) -> f64 {
        (self.len() as f64 * ROW - self.scroll.contentView().bounds().size.height).max(0.)
    }

    pub(super) fn update_arrows(&self) {
        let offset = self.scroll.contentView().bounds().origin.y;
        self.pointer.up.setHidden(offset <= 0.5);
        self.pointer
            .down
            .setHidden(offset >= self.max_offset() - 0.5);
    }

    pub(in crate::ui) fn scroll_by(&self, direction: isize) {
        let clip = self.scroll.contentView();
        let offset = (clip.bounds().origin.y + direction as f64 * ROW).clamp(0., self.max_offset());
        clip.scrollToPoint(NSPoint::new(0., offset));
        self.scroll.reflectScrolledClipView(&clip);
    }

    #[cfg(debug_assertions)]
    pub(in crate::ui) fn visible_arrows(&self) -> (bool, bool) {
        (!self.pointer.up.isHidden(), !self.pointer.down.isHidden())
    }
}

impl Controller {
    pub(in crate::ui) fn stop_menu_hover(&self) {
        if let Some(menu) = self.ivars().menu.get() {
            menu.pointer.hit.set(Hit::Outside);
            if let Some(timer) = menu.pointer.timer.take() {
                timer.invalidate();
            }
        }
        if let Some(bezel) = self.ivars().bezel.get()
            && bezel.panel.ignoresMouseEvents()
        {
            bezel.hide();
        }
    }

    pub(in crate::ui) fn track_menu(&self, event: &NSEvent) {
        if self.ivars().active.get() == Surface::Menu
            && event.windowNumber() == self.menu().panel.windowNumber()
        {
            self.hover_at(event.locationInWindow());
        }
    }

    fn hover_at(&self, point: NSPoint) {
        let menu = self.menu();
        menu.pointer.point.set(point);
        let hit = menu.hit(point);
        if hit == menu.pointer.hit.get() {
            return;
        }
        self.stop_menu_hover();
        menu.pointer.hit.set(hit);
        match hit {
            Hit::Row(row) => {
                menu.select(row, false);
                let delay = self.ivars().settings.get().preview_delay;
                if delay > 0. {
                    menu.pointer.arm(self, delay, false);
                }
            }
            Hit::Arrow(_) => menu.pointer.arm(self, 0.25, true),
            Hit::Outside => {}
        }
    }

    pub(in crate::ui) fn menu_scrolled(&self) {
        let state = self.ivars();
        if state.active.get() != Surface::Menu {
            return;
        }
        let Some(menu) = state.menu.get() else { return };
        menu.update_arrows();
        // A trackpad can change the row under a stationary mouse. Keyboard
        // navigation cancels pointer tracking before revealing the new row.
        if menu.pointer.hit.get() != Hit::Outside {
            self.hover_at(menu.pointer.point.get());
        }
    }

    pub(in crate::ui) fn menu_dwell(&self) {
        let state = self.ivars();
        if state.active.get() != Surface::Menu {
            return;
        }
        let menu = self.menu();
        match menu.pointer.hit.get() {
            Hit::Row(row) if row == menu.table.selectedRow() => {
                menu.pointer.timer.take();
                if let Some(index) = menu.index(row) {
                    let row_rect = menu
                        .table
                        .convertRect_toView(menu.table.rectOfRow(row), None);
                    self.bezel().preview(
                        &state.history.borrow(),
                        index,
                        state.settings.get(),
                        &menu.panel,
                        menu.panel.convertRectToScreen(row_rect),
                    );
                }
            }
            Hit::Arrow(direction) => menu.scroll_by(direction),
            _ => {}
        }
    }
}
