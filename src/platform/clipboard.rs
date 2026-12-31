use crate::clip::{Clip, Format, Item, Source};
use dispatch2::{DispatchQueue, DispatchRetained, MainThreadBound};
use objc2::{
    MainThreadMarker,
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting, NSWorkspace};
use objc2_foundation::{NSArray, NSData, NSDataCompressionAlgorithm, NSString};
use std::{cell::Cell, panic::AssertUnwindSafe, time::SystemTime};

// A pasteboard provider or the pasteboard server can disappear during IPC.
// Keep Objective-C exceptions local to the operation. The next poll still runs.
fn pasteboard_call<T>(operation: impl FnOnce() -> T) -> Option<T> {
    objc2::exception::catch(AssertUnwindSafe(operation)).ok()
}

pub(super) fn change_count(board: &NSPasteboard) -> Option<isize> {
    pasteboard_call(|| board.changeCount())
}

impl Format {
    fn capture(kind: String, bytes: &NSData) -> Self {
        // A screen capture can include both a small PNG and a tens-of-MB TIFF.
        // Compress only large bitmap formats, once and off the main thread.
        let len = bytes.len();
        if len >= 128 * 1024
            && matches!(kind.as_str(), "public.tiff" | "com.microsoft.bmp")
            && let Ok(packed) =
                bytes.compressedDataUsingAlgorithm_error(NSDataCompressionAlgorithm::LZ4)
            && packed.len() < len - len / 8
        {
            return Self {
                kind,
                expanded_len: Some(len),
                data: packed.to_vec(),
            };
        }
        Self {
            kind,
            expanded_len: None,
            data: bytes.to_vec(),
        }
    }

    pub fn original(&self) -> Option<Retained<NSData>> {
        let data = NSData::with_bytes(&self.data);
        let Some(expected) = self.expanded_len else {
            return Some(data);
        };
        let bytes = data
            .decompressedDataUsingAlgorithm_error(NSDataCompressionAlgorithm::LZ4)
            .ok()?;
        (bytes.len() == expected).then_some(bytes)
    }
}

impl Item {
    fn capture(item: &NSPasteboardItem) -> Option<Self> {
        let mut formats = Vec::new();
        for kind in item.types().iter() {
            if let Some(Some(data)) = pasteboard_call(|| item.dataForType(&kind)) {
                formats.push(Format::capture(kind.to_string(), &data));
            }
        }
        (!formats.is_empty()).then_some(Self(formats))
    }

    fn to_pasteboard(&self) -> Option<Retained<NSPasteboardItem>> {
        let object = NSPasteboardItem::new();
        for format in &self.0 {
            if !object.setData_forType(&*format.original()?, &NSString::from_str(&format.kind)) {
                return None;
            }
        }
        Some(object)
    }
}

pub struct Clipboard {
    board: Retained<NSPasteboard>,
    seen: Cell<Option<isize>>,
    reader: DispatchRetained<DispatchQueue>,
}

impl Clipboard {
    pub fn new(board: Retained<NSPasteboard>) -> Self {
        Self {
            seen: Cell::new(change_count(&board)),
            board,
            reader: DispatchQueue::new("io.github.ivan-mezentsev.clipboard-keeper.reader", None),
        }
    }

    /// The idle path performs exactly one call to the pasteboard server.
    pub fn changed(&self) -> Option<isize> {
        let count = change_count(&self.board)?;
        (self.seen.replace(Some(count)) != Some(count)).then_some(count)
    }

    /// Discard a change between the last poll and a confirmed Clear All.
    pub fn skip_current(&self) {
        self.seen.set(change_count(&self.board));
    }

    pub fn read(&self, count: isize, mtm: MainThreadMarker, accept: impl FnOnce(Clip) + 'static) {
        let source = current_source();
        let name = self.board.name().to_string();
        let completion = MainThreadBound::new(accept, mtm);
        // A promised representation (including Universal Clipboard) can be slow.
        // All AppKit objects for the read stay on the reader queue.
        self.reader.exec_async(move || {
            autoreleasepool(|_| {
                let items = pasteboard_call(|| {
                    let board = NSPasteboard::pasteboardWithName(&NSString::from_str(&name));
                    read_items(&board, count)
                });
                let Some(Some(items)) = items else {
                    return;
                };
                let clip = Clip { items, source };
                DispatchQueue::main().exec_async(move || {
                    let mtm = MainThreadMarker::new().expect("main dispatch queue");
                    completion.into_inner(mtm)(clip);
                });
            });
        });
    }

    /// Build every item first. Never clear the user's clipboard for an invalid selection.
    pub fn write(&self, clip: &Clip) -> Option<isize> {
        let count = pasteboard_call(|| self.write_items(clip))??;
        self.seen.set(Some(count));
        Some(count)
    }

    fn write_items(&self, clip: &Clip) -> Option<isize> {
        if clip.is_empty() {
            return None;
        }
        let mut items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
            Vec::with_capacity(clip.items.len());
        for item in &clip.items {
            items.push(ProtocolObject::from_retained(item.to_pasteboard()?));
        }
        let objects = NSArray::from_retained_slice(&items);
        self.board.clearContents();
        if !self.board.writeObjects(&objects) {
            return None;
        }
        Some(self.board.changeCount())
    }
}

fn current_source() -> Source {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication();
    Source {
        name: app
            .as_ref()
            .and_then(|a| a.localizedName())
            .map(|s| s.to_string()),
        path: app
            .and_then(|a| a.bundleURL())
            .and_then(|url| url.path())
            .map(|s| s.to_string()),
        time: SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()
            .map(|t| t.as_secs() as i64),
    }
}

fn read_items(board: &NSPasteboard, count: isize) -> Option<Vec<Item>> {
    if board.changeCount() != count {
        return None;
    }
    let items = board
        .pasteboardItems()?
        .iter()
        .filter_map(|item| Item::capture(&item))
        .collect();
    (board.changeCount() == count).then_some(items)
}

#[cfg(debug_assertions)]
pub fn with_test_board<T>(test: impl FnOnce(Retained<NSPasteboard>) -> T) -> T {
    let board = NSPasteboard::pasteboardWithUniqueName();
    let result = test(board.clone());
    // SAFETY: This is our unique, temporary board. The oneway method isn't
    // generated by objc2-app-kit. The system pasteboard must never receive it.
    unsafe {
        let _: () = objc2::msg_send![&*board, releaseGlobally];
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_bitmaps_remain_byte_exact_without_holding_the_raw_buffer() {
        autoreleasepool(|_| {
            let mut raw = vec![0xff; 4 * 1024 * 1024];
            raw[4123] = 42;
            let image = NSData::with_bytes(&raw);
            let format = Format::capture("public.tiff".into(), &image);
            assert_eq!(format.expanded_len, Some(raw.len()));
            assert!(format.data.len() < raw.len() / 10);
            assert_eq!(format.original().unwrap().to_vec(), raw);
            let plain = Format::capture("public.utf8-plain-text".into(), &image);
            assert_eq!(plain.expanded_len, None);
        });
    }

    // Exercise actual type/data conversion without requiring a pasteboard server.
    // The AppKit check also tests the full round trip on a temporary pasteboard.
    #[test]
    fn appkit_item_round_trip() {
        autoreleasepool(|_| {
            assert!(Item::capture(&NSPasteboardItem::new()).is_none());
            let mut clip = Clip::sample("  \r\nĆao!\0🌱");
            for (kind, data) in [
                ("public.rtf", br"{\rtf1\ansi test}".to_vec()),
                ("org.example.test", vec![0, 63, 255, 75]),
                ("org.example.marker", vec![]),
            ] {
                clip.items[0].0.push(Format {
                    kind: kind.into(),
                    expanded_len: None,
                    data,
                });
            }
            let item = clip.items[0].to_pasteboard().unwrap();
            assert!(Item::capture(&item).unwrap() == clip.items[0]);
        });
    }
}
