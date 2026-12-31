//! Five-column entries text (v1-entries-021). Nightscout `JSON.stringify`s every cell, writes
//! `null` as `""`, joins rows with `\r\n`, and omits a trailing newline. The `csv` crate cannot
//! emit that, so each cell is written with `serde_json`.

use serde_json::Number;

use super::TextFormat;

/// One cell of the five-column text formats.
#[derive(Clone, Copy, Debug)]
pub enum TextCell<'a> {
    Missing,
    /// Renders as `""`.
    Null,
    /// Same `Number` the JSON body emits for that field.
    Number(&'a Number),
    Text(&'a str),
}

/// Appends entries text rows. The `\r\n` separator lives here so callers never write it.
pub struct EntriesTextWriter {
    out: Vec<u8>,
    rows: usize,
    separator: u8,
}

impl EntriesTextWriter {
    pub fn new(format: TextFormat) -> Self {
        Self {
            out: Vec::new(),
            rows: 0,
            separator: format.separator(),
        }
    }

    /// Append one five-cell row (`dateString`, `date`, `sgv`, `direction`, `device`).
    pub fn push_row(&mut self, cells: [TextCell<'_>; 5]) {
        if self.rows > 0 {
            self.out.extend_from_slice(b"\r\n");
        }
        for (index, cell) in cells.into_iter().enumerate() {
            if index > 0 {
                self.out.push(self.separator);
            }
            write_cell(&mut self.out, cell);
        }
        self.rows = self.rows.saturating_add(1);
    }

    /// The bytes written since the last call; the row count stays, so the next row still starts with `\r\n`. A
    /// streamed read sends one chunk per page.
    pub fn take_chunk(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    pub fn finish(self) -> Vec<u8> {
        self.out
    }
}

fn write_cell(out: &mut Vec<u8>, cell: TextCell<'_>) {
    match cell {
        TextCell::Missing => {}
        TextCell::Null => out.extend_from_slice(b"\"\""),
        TextCell::Number(number) => write_json(out, number),
        TextCell::Text(text) => write_json(out, text),
    }
}

fn write_json<T: serde::Serialize + ?Sized>(out: &mut Vec<u8>, value: &T) {
    // `Vec<u8>` I/O cannot fail; `serde_json` only errors on writer failure.
    let _ = serde_json::to_writer(out, value);
}
