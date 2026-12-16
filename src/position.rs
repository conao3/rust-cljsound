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

pub struct Lines(Vec<usize>);

impl Lines {
    pub fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        for (i, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' || (byte == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                starts.push(i + 1);
            }
        }
        Self(starts)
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
        let row = text
            .get(self.0[line]..offset)?
            .trim_end_matches(['\n', '\r']);
        Some(Position {
            line: line.try_into().ok()?,
            character: row.encode_utf16().count().try_into().ok()?,
        })
    }

    pub fn range(&self, text: &str, span: &Span) -> Option<Range> {
        Some(Range {
            start: self.position(text, span.start)?,
            end: self.position(text, span.stop)?,
        })
    }
}
