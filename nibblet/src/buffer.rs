//! Gap buffer: text lives in one array with a movable "gap" at the cursor.
//! Inserts/deletes at the cursor are O(1); moving far away costs one memmove.

pub struct Buffer {
    data: Vec<u8>,
    gap_start: usize, // first byte of the gap
    gap_end: usize,   // first byte after the gap
}

impl Buffer {
    pub fn new() -> Self {
        Buffer {
            data: vec![0; 1024],
            gap_start: 0,
            gap_end: 1024,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.data.len() - (self.gap_end - self.gap_start)
    }

    /// Byte at logical index `i` (must be < len()).
    #[inline]
    pub fn at(&self, i: usize) -> u8 {
        self.data[if i < self.gap_start {
            i
        } else {
            i + (self.gap_end - self.gap_start)
        }]
    }

    fn move_gap(&mut self, pos: usize) {
        if pos < self.gap_start {
            let n = self.gap_start - pos;
            self.data.copy_within(pos..pos + n, self.gap_end - n);
            self.gap_start -= n;
            self.gap_end -= n;
        } else if pos > self.gap_start {
            let n = pos - self.gap_start;
            self.data
                .copy_within(self.gap_end..self.gap_end + n, self.gap_start);
            self.gap_start += n;
            self.gap_end += n;
        }
    }

    /// Make sure the gap is at least `need` bytes.
    pub fn reserve(&mut self, need: usize) {
        if self.gap_end - self.gap_start >= need {
            return;
        }
        let len = self.len();
        let cap = self.data.len();
        let newcap = (cap * 2).max(len + need + 64);
        let tail = cap - self.gap_end;
        self.data.resize(newcap, 0);
        self.data.copy_within(self.gap_end..cap, newcap - tail);
        self.gap_end = newcap - tail;
    }

    /// Insert `s` at logical position `pos`. Returns false if `pos` is out of range.
    pub fn insert(&mut self, pos: usize, s: &[u8]) -> bool {
        if pos > self.len() {
            return false;
        }
        self.reserve(s.len());
        self.move_gap(pos);
        self.data[self.gap_start..self.gap_start + s.len()].copy_from_slice(s);
        self.gap_start += s.len();
        true
    }

    /// Delete `n` bytes after `pos` (clamped to the end of the text).
    pub fn delete(&mut self, pos: usize, n: usize) {
        let len = self.len();
        if pos >= len {
            return;
        }
        let n = n.min(len - pos);
        self.move_gap(pos);
        self.gap_end += n; // the deleted bytes simply become part of the gap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(b: &Buffer) -> Vec<u8> {
        (0..b.len()).map(|i| b.at(i)).collect()
    }

    #[test]
    fn insert_start_middle_end() {
        let mut b = Buffer::new();
        assert!(b.insert(0, b"world"));
        assert!(b.insert(0, b"hello "));
        assert!(b.insert(b.len(), b"!"));
        assert!(b.insert(5, b","));
        assert_eq!(text(&b), b"hello, world!");
        assert!(!b.insert(99, b"x"));
    }

    #[test]
    fn delete_ranges() {
        let mut b = Buffer::new();
        b.insert(0, b"abcdef");
        b.delete(2, 2);
        assert_eq!(text(&b), b"abef");
        b.delete(3, 10); // clamped
        assert_eq!(text(&b), b"abe");
        b.delete(10, 1); // out of range: no-op
        assert_eq!(text(&b), b"abe");
    }

    #[test]
    fn growth_keeps_text_on_both_sides_of_gap() {
        let mut b = Buffer::new();
        let big = vec![b'x'; 5000];
        b.insert(0, b"head");
        b.insert(4, b"tail");
        b.insert(4, &big); // forces reserve while gap is in the middle
        assert_eq!(b.len(), 5008);
        assert_eq!(&text(&b)[..4], b"head");
        assert_eq!(&text(&b)[5004..], b"tail");
    }
}
