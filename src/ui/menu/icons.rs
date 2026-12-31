use crate::ui::window::symbol;
use objc2::{AnyThread, rc::Retained};
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_foundation::{NSData, NSSize, NSString};
use std::{cell::RefCell, collections::HashMap};

pub(crate) const NAMES: [&str; 4] = ["Clipboard", "Stack", "History", "Scissors"];

/// Vector masks let the menu bar choose its foreground color, including when
/// the wallpaper and the system appearance have different brightness.
pub(crate) fn status_icon(index: usize, points: f64) -> Option<Retained<NSImage>> {
    const MASKS: [&[u8]; 4] = [
        include_bytes!("../../../resources/menu/clipboard.svg"),
        include_bytes!("../../../resources/menu/stack.svg"),
        include_bytes!("../../../resources/menu/history.svg"),
        include_bytes!("../../../resources/menu/scissors.svg"),
    ];
    let data = NSData::with_bytes(MASKS[index]);
    let image =
        NSImage::initWithData(NSImage::alloc(), &data).or_else(|| symbol("list.clipboard"))?;
    image.setTemplate(true);
    image.setSize(NSSize::new(points, points));
    Some(image)
}

/// Resolve each source at most once per open menu, only for requested rows.
#[derive(Default)]
pub(super) struct SourceIcons(RefCell<HashMap<String, Retained<NSImage>>>);

impl SourceIcons {
    pub(super) fn get(&self, path: Option<&str>) -> Option<Retained<NSImage>> {
        let path = path.unwrap_or_default();
        if let Some(icon) = self.0.borrow().get(path) {
            return Some(icon.clone());
        }
        let icon = if path.is_empty() {
            symbol("macwindow")?
        } else {
            NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path))
        };
        self.0.borrow_mut().insert(path.into(), icon.clone());
        Some(icon)
    }

    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}
