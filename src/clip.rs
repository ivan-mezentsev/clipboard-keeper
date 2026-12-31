//! A pasteboard snapshot is an ordered list of items, each with ordered UTI/data pairs.
//! Text and thumbnails are views. They never become the source for writes or comparisons.

use serde::{Deserialize, Serialize};
use std::{borrow::Cow, str};

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Format {
    pub kind: String,
    /// Set only for large, losslessly LZ4-compressed bitmap representations.
    pub expanded_len: Option<usize>,
    #[serde(with = "serde_bytes")]
    pub data: Vec<u8>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Item(pub Vec<Format>);

#[derive(Default, Serialize, Deserialize)]
pub struct Source {
    pub name: Option<String>,
    pub path: Option<String>,
    pub time: Option<i64>,
}

#[derive(Serialize, Deserialize)]
pub struct Clip {
    pub items: Vec<Item>,
    pub source: Source,
}

impl Item {
    fn data(&self, kind: &str) -> Option<&[u8]> {
        self.0
            .iter()
            .find(|f| f.kind == kind && f.expanded_len.is_none())
            .map(|f| f.data.as_slice())
    }

    fn text(&self) -> Option<Cow<'_, str>> {
        for kind in [
            "public.utf8-plain-text",
            "public.plain-text",
            "NSStringPboardType",
            "public.text",
        ] {
            if let Some(bytes) = self.data(kind)
                && let Ok(text) = str::from_utf8(bytes)
            {
                return Some(Cow::Borrowed(text));
            }
        }
        for kind in [
            "public.utf16-external-plain-text",
            "public.utf16-plain-text",
        ] {
            if let Some(bytes) = self.data(kind) {
                let (bytes, decode) = match bytes {
                    [0xfe, 0xff, rest @ ..] => (rest, u16::from_be_bytes as fn([u8; 2]) -> u16),
                    [0xff, 0xfe, rest @ ..] => (rest, u16::from_le_bytes as fn([u8; 2]) -> u16),
                    _ => (bytes, u16::from_ne_bytes as fn([u8; 2]) -> u16),
                };
                return Some(Cow::Owned(
                    char::decode_utf16(bytes.as_chunks::<2>().0.iter().copied().map(decode))
                        .map(|ch| ch.unwrap_or(char::REPLACEMENT_CHARACTER))
                        .collect(),
                ));
            }
        }
        ["public.file-url", "public.url", "public.html", "public.rtf"]
            .into_iter()
            .find_map(|kind| str::from_utf8(self.data(kind)?).ok().map(Cow::Borrowed))
    }

    fn image(&self) -> Option<&Format> {
        [
            "public.png",
            "public.jpeg",
            "public.heic",
            "public.heif",
            "public.tiff",
            "com.microsoft.bmp",
            "com.compuserve.gif",
            "public.webp",
            "org.webmproject.webp",
            "public.avif",
        ]
        .into_iter()
        .find_map(|kind| self.0.iter().find(|f| f.kind == kind))
    }
}

impl Clip {
    pub fn is_empty(&self) -> bool {
        !self
            .items
            .iter()
            .any(|item| item.0.iter().any(|f| !f.data.is_empty()))
    }

    pub fn matches(&self, query: &str, case_sensitive: bool) -> bool {
        query.is_empty()
            || self.items.iter().filter_map(Item::text).any(|text| {
                if case_sensitive {
                    text.contains(query)
                } else {
                    text.to_lowercase().contains(query)
                }
            })
    }

    pub fn image(&self) -> Option<&Format> {
        let first = self.items.first()?;
        let image = first.image()?;
        first
            .text()
            .is_none_or(|text| text.is_empty())
            .then_some(image)
    }

    pub fn title(&self) -> Option<Cow<'_, str>> {
        fn first_line(text: &str) -> &str {
            text.trim_start()
                .split(['\n', '\r', '\u{2028}', '\u{2029}'])
                .next()
                .unwrap_or_default()
                .trim_end()
        }
        // Most pasteboard text is UTF-8. Keep even very long lines borrowed
        // from the snapshot until AppKit lays out the visible row.
        let text = self
            .items
            .iter()
            .filter_map(Item::text)
            .find(|s| !s.is_empty())?;
        Some(match text {
            Cow::Borrowed(text) => Cow::Borrowed(first_line(text)),
            Cow::Owned(text) => Cow::Owned(first_line(&text).to_owned()),
        })
    }

    pub fn preview(&self, limit: usize) -> Option<String> {
        let mut preview = String::new();
        let mut left = limit;
        for (i, text) in self.items.iter().filter_map(Item::text).enumerate() {
            if i != 0 {
                preview.push('\n');
                left -= 1;
            }
            for ch in text.chars() {
                if ch.len_utf16() > left {
                    return Some(preview);
                }
                preview.push(ch);
                left -= ch.len_utf16();
            }
            if left == 0 {
                break;
            }
        }
        (!preview.is_empty()).then_some(preview)
    }

    pub fn byte_len(&self) -> usize {
        self.items
            .iter()
            .flat_map(|item| &item.0)
            .map(|f| f.expanded_len.unwrap_or(f.data.len()))
            .sum()
    }

    #[cfg(any(test, debug_assertions))]
    pub fn sample(text: &str) -> Self {
        Self {
            items: vec![Item(vec![Format {
                kind: "public.utf8-plain-text".into(),
                expanded_len: None,
                data: text.as_bytes().to_vec(),
            }])],
            source: Source::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_search_never_change_bytes() {
        let raw = format!(" \r\n{}!\nSkrivena REČ\0  ", "👨‍👩‍👧".repeat(40));
        let mut clip = Clip::sample(&raw);
        clip.source.name = Some("Editor".into());
        assert_eq!(clip.title().unwrap(), format!("{}!", "👨‍👩‍👧".repeat(40)));
        assert!(clip.matches("reč", false));
        assert!(!clip.matches("editor", false));
        assert_eq!(clip.preview(2_000).unwrap(), raw);
        assert_eq!(clip.items[0].0[0].data, raw.as_bytes());
    }

    #[test]
    fn labels_do_not_guess_visible_width_from_character_count() {
        for glyph in ["i", "W", "Đ", "Ž", "🦀", "c\u{30c}"] {
            let line = glyph.repeat(150);
            let raw = format!("   {line}   \r\nsecond line");
            let clip = Clip::sample(&raw);
            assert!(matches!(clip.title(), Some(Cow::Borrowed(title)) if title == line));
            assert!(clip.matches("second", true));
            assert_eq!(clip.items[0].0[0].data, raw.as_bytes());
        }
    }

    #[test]
    fn preview_stops_before_split_surrogate() {
        let prefix = "x".repeat(1_999);
        let clip = Clip::sample(&format!("{prefix}🌍hidden"));
        assert_eq!(clip.preview(2_000).unwrap(), prefix);
        assert!(clip.matches("hidden", false));
    }

    #[test]
    fn binary_and_multiple_items() {
        let mut clip = Clip::sample("");
        assert!(clip.is_empty());
        clip.items[0].0[0] = Format {
            kind: "public.png".into(),
            expanded_len: None,
            data: vec![0, 255, 1],
        };
        assert!(!clip.is_empty());
        assert_eq!(clip.image().unwrap().data, [0, 255, 1]);
        assert_eq!(clip.title(), None);
        assert_eq!(clip.preview(2_000), None);
        assert_eq!(clip.byte_len(), 3);
        clip.items.push(Item(vec![Format {
            kind: "public.utf16-external-plain-text".into(),
            expanded_len: None,
            data: vec![0xfe, 0xff, 0x01, 0x10],
        }]));
        assert_eq!(clip.preview(2_000).unwrap(), "Đ");
        assert!(clip.matches("đ", false));
    }
}
