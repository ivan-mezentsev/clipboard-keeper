pub(super) mod icons;
mod pointer;

use super::{
    Controller,
    window::{background, content_label, label, panel, rect, screen, symbol, tr},
};
use crate::{clip::Clip, history::History, settings::Settings};
use icons::SourceIcons;
use objc2::{
    MainThreadMarker, MainThreadOnly,
    rc::Retained,
    runtime::{ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::*;
use objc2_foundation::{NSEdgeInsets, NSIndexSet, NSRect, NSSize, NSString, ns_string};
use pointer::Pointer;
use std::cell::{Cell, RefCell};

const INSET: f64 = 4.;
const ROW: f64 = 26.;
const TOP: f64 = 36.;
const BOTTOM: f64 = 28.;
const ARROW: f64 = 12.;

#[derive(Clone, Copy)]
pub(super) enum Refresh {
    Open,
    History,
    Filter,
    Removed(isize),
}

pub fn status_item(owner: &Controller, icon: usize) -> Retained<NSStatusItem> {
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
    if let Some(button) = item.button(owner.mtm()) {
        button.setToolTip(Some(ns_string!("Clipboard Keeper")));
        button.setAccessibilityLabel(Some(ns_string!("Clipboard Keeper")));
        owner.bind(&button, sel!(toggleMenu:));
    }
    set_icon(&item, icon, owner.mtm());
    item
}

pub fn set_icon(item: &NSStatusItem, icon: usize, mtm: MainThreadMarker) {
    if let Some(button) = item.button(mtm) {
        button.setImage(icons::status_icon(icon, 18.).as_deref());
    }
}

pub fn main_menu(owner: &Controller) -> Retained<NSMenu> {
    let mtm = owner.mtm();
    let root = NSMenu::new(mtm);
    let submenu = |title: &str| {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &tr(title));
        let item = NSMenuItem::new(mtm);
        item.setSubmenu(Some(&menu));
        root.addItem(&item);
        menu
    };
    let app = submenu("Clipboard Keeper");
    let edit = submenu("Edit");
    // SAFETY: Target actions are registered on the app delegate or standard
    // Cocoa responder chain and all take a single sender.
    unsafe {
        for (title, action, key) in [
            ("About Clipboard Keeper", sel!(about:), ""),
            ("Settings…", sel!(preferences:), ","),
            ("Quit Clipboard Keeper", sel!(quit:), "q"),
        ] {
            app.addItemWithTitle_action_keyEquivalent(
                &tr(title),
                Some(action),
                &NSString::from_str(key),
            )
            .setTarget(Some(owner));
        }
        for (title, action, key) in [
            ("Undo", sel!(undo:), "z"),
            ("Cut", sel!(cut:), "x"),
            ("Copy", sel!(copy:), "c"),
            ("Paste", sel!(paste:), "v"),
            ("Select All", sel!(selectAll:), "a"),
        ] {
            edit.addItemWithTitle_action_keyEquivalent(
                &tr(title),
                Some(action),
                &NSString::from_str(key),
            );
        }
        edit.addItemWithTitle_action_keyEquivalent(
            &tr("Search…"),
            Some(sel!(search:)),
            ns_string!("f"),
        )
        .setTarget(Some(owner));
    }
    root
}

/// A single line may be megabytes long. Stop giving AppKit more text once
/// the measured prefix overflows the field. The cell itself handles the ellipsis.
fn set_title(field: &NSTextField, clip: &Clip) {
    let Some(title) = clip.title() else {
        field.setStringValue(&content_label(clip, None));
        return;
    };
    let mut bytes = 1024;
    loop {
        let end = title.floor_char_boundary(bytes.min(title.len()));
        field.setStringValue(&NSString::from_str(&title[..end]));
        if end == title.len()
            || field
                .cell()
                .is_some_and(|cell| cell.cellSize().width > field.frame().size.width)
        {
            break;
        }
        bytes = bytes.saturating_mul(2);
    }
}

/// Keep the status item above the menu. On narrow screens leave enough
/// space for a preview on at least one side, preferring the left.
fn menu_area(screen: NSRect, center: f64, settings: &Settings) -> NSRect {
    let available = (screen.size.width - 12.).max(0.);
    let reserve = if settings.preview_delay > 0. {
        (available - 300.).clamp(0., 206.)
    } else {
        0.
    };
    let width = settings.menu_width.min(available - reserve);
    let left = screen.origin.x + 6.;
    let right = left + available - width;
    let mut x = (center - width / 2.).clamp(left, right);
    if x - left < reserve && right - x < reserve {
        x = if center >= left + reserve {
            left + reserve
        } else {
            right - reserve
        };
    }
    rect(x.round(), screen.origin.y, width, screen.size.height)
}

fn menu_background(panel: &NSPanel) -> Retained<NSVisualEffectView> {
    const RADIUS: f64 = 13.;
    const SIDE: f64 = 2. * RADIUS + 1.;
    let content = background(panel, NSVisualEffectMaterial::Menu, RADIUS);
    // The effect view's mask shapes the window shadow; the layer clips subviews.
    let draw = block2::RcBlock::new(|bounds| {
        NSColor::blackColor().setFill();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bounds, RADIUS, RADIUS).fill();
        objc2::runtime::Bool::YES
    });
    let mask = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(SIDE, SIDE), false, &draw);
    mask.setCapInsets(NSEdgeInsets {
        top: RADIUS,
        left: RADIUS,
        bottom: RADIUS,
        right: RADIUS,
    });
    content.setMaskImage(Some(&mask));
    content
}

pub struct Menu {
    pub panel: Retained<NSPanel>,
    pub table: Retained<NSTableView>,
    pub(super) search: Retained<NSSearchField>,
    matches: RefCell<Vec<usize>>,
    scroll: Retained<NSScrollView>,
    empty: Retained<NSTextField>,
    count: Retained<NSTextField>,
    buttons: [Retained<NSButton>; 4],
    separator: Retained<NSBox>,
    column: Retained<NSTableColumn>,
    area: Cell<NSRect>,
    icons: SourceIcons,
    pointer: Pointer,
}

impl Menu {
    pub fn new(owner: &Controller) -> Self {
        let mtm = owner.mtm();
        let panel = panel(mtm, true);
        panel.setDelegate(Some(ProtocolObject::from_ref(owner)));
        panel.setAcceptsMouseMovedEvents(true);
        let content = menu_background(&panel);
        let search =
            NSSearchField::initWithFrame(NSSearchField::alloc(mtm), rect(0., 0., 300., 24.));
        search.setPlaceholderString(Some(&tr("Search history")));
        // Handle edits synchronously, including IME input and the field's clear button.
        search.setSendsWholeSearchString(true);
        // SAFETY: The controller conforms to NSSearchFieldDelegate and owns the field.
        unsafe { search.setDelegate(Some(ProtocolObject::from_ref(owner))) };
        owner.bind(&search, sel!(filter:));
        content.addSubview(&search);

        let table = NSTableView::initWithFrame(NSTableView::alloc(mtm), rect(0., 0., 300., ROW));
        table.setStyle(NSTableViewStyle::Plain);
        table.setHeaderView(None);
        table.setRowHeight(ROW);
        table.setIntercellSpacing(NSSize::new(0., 0.));
        table.setUsesAutomaticRowHeights(false);
        table.setBackgroundColor(&NSColor::clearColor());
        table.setAllowsMultipleSelection(false);
        table.setAllowsTypeSelect(false);
        let column =
            NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("Clip"));
        column.setWidth(300.);
        table.addTableColumn(&column);
        table.setColumnAutoresizingStyle(
            NSTableViewColumnAutoresizingStyle::LastColumnOnlyAutoresizingStyle,
        );
        // SAFETY: The controller owns this table and remains its live delegate/data source.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(owner)));
            table.setDelegate(Some(ProtocolObject::from_ref(owner)));
        }
        owner.bind(&table, sel!(choose:));
        let scroll = NSScrollView::new(mtm);
        scroll.setHasVerticalScroller(false);
        scroll.setHasHorizontalScroller(false);
        scroll.setVerticalLineScroll(ROW);
        scroll.setVerticalScrollElasticity(NSScrollElasticity::None);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&table));
        content.addSubview(&scroll);
        let pointer = Pointer::new(owner, &scroll, &content);
        let empty = label(mtm, "", 14.);
        empty.setAlignment(NSTextAlignment::Center);
        empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
        content.addSubview(&empty);

        let separator = NSBox::new(mtm);
        separator.setBoxType(NSBoxType::Separator);
        content.addSubview(&separator);
        let count = label(mtm, "", 12.);
        count.setTextColor(Some(&NSColor::secondaryLabelColor()));
        content.addSubview(&count);

        // SAFETY: AppKit exports the immutable regular font weight.
        let glyphs = NSImageSymbolConfiguration::configurationWithPointSize_weight(15., unsafe {
            NSFontWeightRegular
        });
        let button = |name: &str, hint: &str, action: Sel| {
            let button = NSButton::new(mtm);
            button.setTitle(ns_string!(""));
            button.setToolTip(Some(&tr(hint)));
            button.setAccessibilityLabel(Some(&tr(hint)));
            button.setImage(
                symbol(name)
                    .and_then(|image| image.imageWithSymbolConfiguration(&glyphs))
                    .as_deref(),
            );
            button.setImagePosition(NSCellImagePosition::ImageOnly);
            button.setBordered(false);
            owner.bind(&button, action);
            content.addSubview(&button);
            button
        };
        let buttons = [
            button("trash", "Clear All…", sel!(clearAll:)),
            button("gearshape", "Settings…  ⌘,", sel!(preferences:)),
            button("info.circle", "About Clipboard Keeper", sel!(about:)),
            button("power", "Quit Clipboard Keeper  ⌘Q", sel!(quit:)),
        ];
        Self {
            panel,
            table,
            search,
            matches: RefCell::default(),
            scroll,
            empty,
            count,
            buttons,
            separator,
            column,
            area: Cell::new(NSRect::ZERO),
            icons: SourceIcons::default(),
            pointer,
        }
    }

    pub fn show(&self, history: &History, status: &NSStatusItem, settings: &Settings) {
        let mtm = self.panel.mtm();
        let anchor = status.button(mtm).and_then(|button| button.window());
        let area = anchor
            .as_ref()
            .and_then(|w| w.screen())
            .map_or_else(|| screen(mtm), |s| s.visibleFrame());
        let center = anchor.map_or(area.origin.x + area.size.width / 2., |w| {
            w.frame().origin.x + w.frame().size.width / 2.
        });
        self.area.set(menu_area(area, center, settings));
        self.refresh(history, settings, Refresh::Open);
        self.panel.makeKeyAndOrderFront(None);
        if settings.focus_search {
            self.focus_search();
        } else {
            self.panel.makeFirstResponder(Some(&self.table));
        }
    }

    /// Grow downward from the status item. A short list, including a filtered
    /// list, gets no empty scrolling bands, and the search field stays in place.
    fn layout(&self, count: usize) {
        let area = self.area.get();
        let w = area.size.width;
        let available = (area.size.height - 12. - TOP - BOTTOM).max(ROW);
        let arrow = if count as f64 * ROW > available {
            ARROW
        } else {
            0.
        };
        let rows = (count.max(1) as f64).min(((available - arrow * 2.) / ROW).floor().max(1.));
        let height = TOP + BOTTOM + rows * ROW + arrow * 2.;
        let frame = rect(
            area.origin.x,
            area.origin.y + area.size.height - height - 4.,
            w,
            height,
        );
        let previous = self.panel.frame();
        if previous == frame {
            return;
        }
        self.panel.setFrame_display(frame, false);
        if previous.size != frame.size {
            self.panel.invalidateShadow();
        }
        self.search.setFrame(rect(6., height - 30., w - 12., 24.));
        let list = rect(INSET, BOTTOM + arrow, w - 2. * INSET, rows * ROW);
        self.scroll.setFrame(list);
        self.column.setWidth(list.size.width);
        self.pointer.layout(list, arrow);
        self.empty
            .setFrame(rect(8., BOTTOM + (rows * ROW - 18.) / 2., w - 16., 18.));
        self.separator.setFrame(rect(6., BOTTOM - 1., w - 12., 1.));
        self.count.setFrame(rect(9., 5., w - 150., 17.));
        for (i, button) in self.buttons.iter().rev().enumerate() {
            button.setFrame(rect(w - 35. - 32. * i as f64, 0., 30., BOTTOM - 1.));
        }
    }

    pub fn focus_search(&self) {
        self.panel.makeFirstResponder(Some(&self.search));
        // SAFETY: No sender required for this standard editing action.
        unsafe { self.search.selectText(None) };
    }

    pub fn hide(&self) {
        self.panel.orderOut(None);
        self.search.setStringValue(ns_string!(""));
        self.matches.borrow_mut().clear();
        self.table.reloadData();
        self.icons.clear();
    }

    pub fn refresh(&self, history: &History, settings: &Settings, refresh: Refresh) {
        if matches!(refresh, Refresh::Open)
            || (matches!(refresh, Refresh::History) && settings.reset_search)
        {
            self.search.setStringValue(ns_string!(""));
        }
        let query = self.search.stringValue().to_string();
        let matches = history.search(&query, settings.case_sensitive);
        let len = matches.len();
        let total = history.entries().len();
        self.buttons[0].setEnabled(total != 0);
        self.count
            .setStringValue(&NSString::from_str(&if query.is_empty() {
                format!("{} · {total}", tr("History"))
            } else {
                format!("{len} {} {total}", tr("of"))
            }));
        self.empty.setStringValue(&tr(if total == 0 {
            "History is empty"
        } else {
            "No matches"
        }));
        self.empty.setHidden(len > 0);
        *self.matches.borrow_mut() = matches;
        self.layout(len);
        self.table
            .selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSet(), false);
        self.table.reloadData();
        if len > 0 {
            if let Refresh::Removed(row) = refresh {
                self.select(row.min(len as isize - 1), true);
            } else {
                self.table.scrollRowToVisible(0);
            }
        } else if matches!(refresh, Refresh::Removed(_)) && settings.focus_search {
            self.focus_search();
        }
        self.update_arrows();
    }

    pub fn len(&self) -> isize {
        self.matches.borrow().len() as isize
    }

    pub fn index(&self, row: isize) -> Option<usize> {
        self.matches
            .borrow()
            .get(usize::try_from(row).ok()?)
            .copied()
    }

    fn select(&self, row: isize, reveal: bool) {
        if row != self.table.selectedRow() {
            self.table.selectRowIndexes_byExtendingSelection(
                &NSIndexSet::indexSetWithIndex(row as usize),
                false,
            );
        }
        if reveal {
            self.table.scrollRowToVisible(row);
        }
    }

    pub fn move_selection(&self, delta: isize) {
        let len = self.len();
        if len == 0 {
            return;
        }
        let row = match self.table.selectedRow() {
            -1 if delta < 0 => len - 1,
            current => (current + delta).clamp(0, len - 1),
        };
        self.panel.makeFirstResponder(Some(&self.table));
        self.select(row, true);
    }

    pub fn row(&self, history: &History, row: isize, show_icon: bool) -> Option<Retained<NSView>> {
        let clip = history.entries().get(self.index(row)?)?;
        let id = ns_string!("ClipRow");
        let width = self.column.width();
        // SAFETY: Only programmatically constructed cells use this identifier.
        let reused = unsafe { self.table.makeViewWithIdentifier_owner(id, None) };
        let cell = reused
            .and_then(|view| view.downcast::<NSTableCellView>().ok())
            .unwrap_or_else(|| {
                let mtm = self.panel.mtm();
                let cell = NSTableCellView::initWithFrame(
                    NSTableCellView::alloc(mtm),
                    rect(0., 0., width, ROW),
                );
                cell.setIdentifier(Some(id));
                let text = label(mtm, "", 14.);
                text.setUsesSingleLineMode(true);
                text.setMaximumNumberOfLines(1);
                text.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                text.setAllowsDefaultTighteningForTruncation(false);
                text.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
                let icon = NSImageView::new(mtm);
                icon.setFrame(rect(0., 0., ROW, ROW));
                icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
                cell.addSubview(&icon);
                cell.addSubview(&text);
                // SAFETY: The two views remain owned by the cell's view hierarchy.
                unsafe {
                    cell.setTextField(Some(&text));
                    cell.setImageView(Some(&icon));
                }
                cell
            });
        // SAFETY: The cell retains both subviews even when reused for a different row.
        let (icon, text) = unsafe { (cell.imageView()?, cell.textField()?) };
        let image = show_icon
            .then(|| self.icons.get(clip.source.path.as_deref()))
            .flatten();
        icon.setImage(image.as_deref());
        icon.setHidden(!show_icon);
        let x = if show_icon { ROW + 1. } else { 2. };
        cell.setFrameSize(NSSize::new(width, ROW));
        text.setFrame(rect(x, 4., width - x - 2., 19.));
        set_title(&text, clip);
        Some(cell.into_super())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_menu_makes_room_for_a_card_only_when_previews_are_enabled() {
        for width in [800., 1024., 1280., 1920.] {
            let screen = rect(-width, 25., width, 768.);
            for center in [-width + 16., -width / 2., -20.] {
                let mut settings = Settings {
                    menu_width: 900.,
                    ..Settings::default()
                };
                let area = menu_area(screen, center, &settings);
                let right = area.origin.x + area.size.width;
                assert!(area.origin.x >= -width && right <= 0.);
                assert!(area.origin.x <= center && right >= center);
                assert!(area.origin.x + width >= 212. || -right >= 212.);
                settings.preview_delay = 0.;
                let area = menu_area(screen, center, &settings);
                assert_eq!(area.size.width, 900_f64.min(width - 12.));
            }
        }
    }
}
