use crate::clip::Clip;
use std::sync::Arc;

pub type Snapshot = Vec<Arc<Clip>>;

#[derive(Default)]
pub struct History {
    entries: Snapshot,
    cursor: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Move {
    Newer,
    Older,
    First,
    Last,
    PageUp(usize),
    PageDown(usize),
    Index(usize),
}

impl History {
    pub fn restore(mut entries: Snapshot, limit: usize) -> Self {
        entries.truncate(limit);
        Self { entries, cursor: 0 }
    }

    pub fn entries(&self) -> &[Arc<Clip>] {
        &self.entries
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn add(
        &mut self,
        clip: Clip,
        limit: usize,
        deduplicate: bool,
        skip_consecutive: bool,
    ) -> bool {
        if clip.is_empty()
            || (deduplicate || skip_consecutive)
                && self
                    .entries
                    .first()
                    .is_some_and(|top| top.items == clip.items)
        {
            return false;
        }
        if deduplicate {
            self.entries.retain(|entry| entry.items != clip.items);
        }
        self.entries.insert(0, Arc::new(clip));
        self.entries.truncate(limit);
        self.cursor = 0;
        true
    }

    pub fn resize(&mut self, limit: usize) -> bool {
        let previous_len = self.entries.len();
        self.entries.truncate(limit);
        self.clamp_cursor();
        previous_len != self.entries.len()
    }

    pub fn promote(&mut self, index: usize) -> bool {
        if index >= self.entries.len() {
            return false;
        }
        self.cursor = 0;
        self.entries[..=index].rotate_right(1);
        index > 0
    }

    pub fn delete(&mut self) -> bool {
        self.delete_at(self.cursor)
    }

    /// Removing a search result must not move the bezel to a different clip.
    pub fn delete_at(&mut self, index: usize) -> bool {
        if self.entries.try_remove(index).is_none() {
            return false;
        }
        if index < self.cursor {
            self.cursor -= 1;
        }
        self.clamp_cursor();
        true
    }

    fn clamp_cursor(&mut self) {
        self.cursor = self.cursor.min(self.entries.len().saturating_sub(1));
    }

    /// Report whether the preview actually changed. Trackpads keep sending
    /// scroll events after reaching the end of the list.
    pub fn navigate(&mut self, direction: Move, wrap: bool) -> bool {
        let last = self.entries.len().saturating_sub(1);
        let index = self.cursor;
        self.cursor = match direction {
            Move::Newer if wrap && index == 0 => last,
            Move::Newer => index.saturating_sub(1),
            Move::Older if wrap && index == last => 0,
            Move::Older => (index + 1).min(last),
            Move::First => 0,
            Move::Last => last,
            Move::PageUp(step) => index.saturating_sub(step),
            Move::PageDown(step) => index.saturating_add(step).min(last),
            Move::Index(i) if i <= last => i,
            Move::Index(_) => index,
        };
        self.cursor != index
    }

    pub fn search(&self, query: &str, case_sensitive: bool) -> Vec<usize> {
        let needle = if case_sensitive {
            query.to_owned()
        } else {
            query.to_lowercase()
        };
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, clip)| clip.matches(&needle, case_sensitive).then_some(i))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::Format;

    fn history(count: usize) -> History {
        let mut history = History::default();
        for i in 0..count {
            history.add(Clip::sample(&format!("item {i}")), 40, false, true);
        }
        history
    }

    #[test]
    fn equality_includes_items_and_formats_but_not_the_clock_or_source() {
        let mut h = History::default();
        assert!(!h.add(Clip::sample(""), 40, false, true));
        assert!(h.add(Clip::sample("  "), 40, false, true));
        let mut same = Clip::sample("  ");
        same.source.time = Some(123);
        assert!(!h.add(same, 40, false, true));
        assert_eq!(h.entries[0].source.time, None);
        let mut rich = Clip::sample("  ");
        rich.items[0].0.push(Format {
            kind: "public.rtf".into(),
            expanded_len: None,
            data: vec![0, 1],
        });
        assert!(h.add(rich, 40, true, true));
        assert_eq!(h.entries.len(), 2);
    }

    #[test]
    fn duplicates_and_promotion() {
        let mut h = History::default();
        for s in ["A", "B", "A", "C"] {
            h.add(Clip::sample(s), 40, false, true);
        }
        assert_eq!(h.search("a", false), [1, 3]);
        h.add(Clip::sample("A"), 40, true, true);
        assert_eq!(h.search("a", false), [0]);
        assert!(h.promote(2));
        assert_eq!(h.entries[0].preview(2_000).unwrap(), "B");
        assert_eq!(h.cursor(), 0);
        assert!(!h.promote(3));
    }

    #[test]
    fn consecutive_copies_and_case_sensitive_search_are_independent() {
        let mut h = History::default();
        for s in ["Čaša", "Čaša", "čaša", "Čaša"] {
            assert!(h.add(Clip::sample(s), 10, false, false));
        }
        assert_eq!(h.search("ČAŠA", false), [0, 1, 2, 3]);
        assert_eq!(h.search("čaša", true), [1]);
        assert_eq!(h.search("Čaša", true), [0, 2, 3]);
        assert!(!h.add(Clip::sample("Čaša"), 10, false, true));
        assert!(h.add(Clip::sample("čaša"), 10, true, false));
        assert!(h.add(Clip::sample("Čaša"), 10, true, false));
        assert_eq!(h.entries.len(), 2);
    }

    #[test]
    fn removal_of_a_filtered_item_keeps_the_card_on_the_same_clip() {
        let mut h = history(20);
        h.navigate(Move::PageDown(7), false);
        let current = h.entries[h.cursor()].clone();
        let results = h.search("item 16", true);
        assert_eq!(results, [3]);
        assert!(h.delete_at(results[0]));
        assert_eq!(h.cursor(), 6);
        assert!(Arc::ptr_eq(&h.entries[h.cursor()], &current));
        assert!(h.delete_at(10));
        assert_eq!(h.cursor(), 6);
        assert!(Arc::ptr_eq(&h.entries[h.cursor()], &current));
        assert!(!h.delete_at(usize::MAX));
        assert_eq!(h.entries.len(), 18);
        assert!(h.delete_at(h.cursor()));
        assert_eq!(h.entries[h.cursor()].title().as_deref(), Some("item 11"));
    }

    #[test]
    fn full_depth_search_and_capacity() {
        let mut h = history(50);
        assert_eq!(h.entries.len(), 40);
        assert_eq!(h.search("ItEM 10", false), [39]);
        h.navigate(Move::Last, false);
        assert!(h.resize(10));
        assert_eq!(h.cursor(), 9);
        assert_eq!(h.entries[9].preview(2_000).unwrap(), "item 40");
        h.add(Clip::sample("new"), 10, false, true);
        assert_eq!(h.cursor(), 0);
        assert_eq!(h.entries.len(), 10);
    }

    #[test]
    fn cursor_bounds_and_wrapping() {
        let mut h = history(15);
        for (direction, expected) in [
            (Move::Newer, 14),
            (Move::Older, 0),
            (Move::PageDown(10), 10),
            (Move::PageDown(10), 14),
            (Move::PageUp(10), 4),
            (Move::PageUp(10), 0),
            (Move::Index(9), 9),
            (Move::Index(15), 9),
            (Move::First, 0),
            (Move::Last, 14),
        ] {
            h.navigate(direction, true);
            assert_eq!(h.cursor(), expected);
        }
        assert!(!h.navigate(Move::Older, false));
        assert_eq!(h.cursor(), 14);
        while h.delete() {
            assert_eq!(h.cursor(), h.entries.len().saturating_sub(1));
        }
        assert!(!h.navigate(Move::Older, true));
        assert_eq!(h.cursor(), 0);
        assert!(h.entries.is_empty());
    }
}
