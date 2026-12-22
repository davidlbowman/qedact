#[derive(Clone, Debug, PartialEq)]
struct Change {
    written: (usize, usize),
    original: (usize, usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rewritten {
    pub text: String,
    changes: Vec<Change>,
}

impl Rewritten {
    pub fn with_capacity(length: usize) -> Rewritten {
        Rewritten { text: String::with_capacity(length), changes: Vec::new() }
    }

    pub fn keep(&mut self, unchanged: &str) {
        self.text.push_str(unchanged);
    }

    pub fn replace(&mut self, original: (usize, usize), written: &str) {
        let start = self.text.len();
        self.text.push_str(written);
        self.changes.push(Change { written: (start, self.text.len()), original });
    }

    pub fn is_changed(&self) -> bool {
        !self.changes.is_empty()
    }

    pub fn to_original(&self, start: usize, end: usize) -> (usize, usize) {
        let after = |change: &Change, offset: usize| change.original.1 + offset - change.written.1;
        let before_start = self.changes.partition_point(|change| change.written.0 <= start);
        let original_start = match before_start.checked_sub(1).map(|last| &self.changes[last]) {
            Some(change) if start < change.written.1 => change.original.0,
            Some(change) => after(change, start),
            None => start,
        };
        let before_end = self.changes.partition_point(|change| change.written.0 < end);
        let original_end = match before_end.checked_sub(1).map(|last| &self.changes[last]) {
            Some(change) if end < change.written.1 => change.original.1,
            Some(change) => after(change, end),
            None => end,
        };
        (original_start, original_end)
    }
}
