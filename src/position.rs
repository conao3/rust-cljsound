use serde::{Deserialize, Serialize};

use crate::checker::generated::CljsoundSpan as Span;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

/// Rows longer than this get checkpoints, so that a position lookup never
/// scans much more than this many bytes.
const CHECKPOINT_BYTES: usize = 1024;

/// Line starts, and for long rows the UTF-16 column at regular byte offsets.
pub struct Lines(Vec<usize>, Vec<(usize, usize)>);

impl Lines {
    pub fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        for (i, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' || (byte == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                starts.push(i + 1);
            }
        }
        let mut checkpoints = Vec::new();
        for (i, &start) in starts.iter().enumerate() {
            let stop = starts.get(i + 1).copied().unwrap_or(text.len());
            if stop - start <= CHECKPOINT_BYTES {
                continue;
            }
            let (mut from, mut units) = (start, 0);
            while stop - from > CHECKPOINT_BYTES {
                let next = text.ceil_char_boundary(from + CHECKPOINT_BYTES);
                units += text[from..next].encode_utf16().count();
                checkpoints.push((next, units));
                from = next;
            }
        }
        Self(starts, checkpoints)
    }

    pub fn offset(&self, text: &str, p: Position) -> Option<usize> {
        let line = p.line as usize;
        let start = *self.0.get(line)?;
        let stop = self.0.get(line + 1).copied().unwrap_or(text.len());
        let row = text.get(start..stop)?.trim_end_matches(['\n', '\r']);
        let target = p.character as usize;
        let mut units = 0;
        for (i, ch) in row.char_indices() {
            if units == target {
                return Some(start + i);
            }
            units += ch.len_utf16();
            if units > target {
                return None;
            }
        }
        Some(start + row.len())
    }

    fn position(&self, text: &str, offset: u64) -> Option<Position> {
        let offset = usize::try_from(offset).ok()?;
        let line = self.0.partition_point(|start| *start <= offset) - 1;
        let start = self.0[line];
        let row = text.get(start..offset)?.trim_end_matches(['\n', '\r']);
        let character = if row.len() < CHECKPOINT_BYTES {
            row.encode_utf16().count()
        } else {
            self.long_row_column(start, row)
        };
        Some(Position {
            line: line.try_into().ok()?,
            character: character.try_into().ok()?,
        })
    }

    #[cold]
    fn long_row_column(&self, start: usize, row: &str) -> usize {
        let end = start + row.len();
        let index = self.1.partition_point(|(at, _)| *at <= end);
        match self.1[..index].last() {
            Some(&(at, units)) if at > start => units + row[at - start..].encode_utf16().count(),
            _ => row.encode_utf16().count(),
        }
    }

    pub fn range(&self, text: &str, span: &Span) -> Option<Range> {
        Some(Range {
            start: self.position(text, span.start)?,
            end: self.position(text, span.stop)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoints_do_not_change_columns() {
        let long = "aé😀b\"".repeat(700);
        let text = format!("{long}\r\nshort é\r{long}\n\n{long}\r{long}");
        let lines = Lines::new(&text);
        assert!(lines.1.len() > 12);
        for offset in (0..=text.len()).filter(|i| text.is_char_boundary(*i)) {
            let start = lines.0[lines.0.partition_point(|start| *start <= offset) - 1];
            let row = text[start..offset].trim_end_matches(['\n', '\r']);
            let position = lines.position(&text, offset as u64).unwrap();
            assert_eq!(position.character as usize, row.encode_utf16().count());
        }
        assert!(lines.position(&text, 2).is_none());
    }
}
