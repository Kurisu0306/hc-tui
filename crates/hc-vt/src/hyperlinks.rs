//! OSC 8 hyperlink and logical-line queries over a viewport snapshot.
//!
//! `libghostty-vt` tracks per-row and per-cell hyperlink flags so rows
//! without OSC 8 links skip in a single FFI call. All returned URIs are
//! copied into owned Rust strings before any subsequent terminal mutation.

use std::mem;

use crate::data::Wide;
use crate::ffi;
use crate::screen_text::KITTY_UNICODE_PLACEHOLDER;
use crate::vt::{Error, Vt};

/// Maximum number of wrapped rows inspected above/below a clicked row
/// when reconstructing a logical line for plain-text URL detection.
const MAX_WRAP_LOOKAROUND: usize = 16;

/// A contiguous run of cells on one viewport row sharing an OSC 8 URI.
/// Columns are half-open `[start_col, end_col)` in viewport coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewportHyperlink {
    pub row: u16,
    pub start_col: u16,
    pub end_col: u16,
    pub uri: String,
}

fn viewport_point(x: u16, y: u32) -> ffi::Point {
    ffi::Point {
        tag: ffi::POINT_TAG_VIEWPORT,
        value: ffi::PointValue {
            coordinate: ffi::PointCoordinate { x, y },
        },
    }
}

fn ok(rc: i32) -> Result<(), Error> {
    if rc == ffi::SUCCESS {
        Ok(())
    } else {
        Err(Error::Ghostty(rc))
    }
}

impl Vt {
    /// Visible OSC 8 hyperlink spans within `[0..max_cols, 0..max_rows)`
    /// of the current viewport, ordered top-to-bottom, left-to-right.
    pub fn viewport_hyperlinks(
        &self,
        max_cols: u16,
        max_rows: u16,
    ) -> Result<Vec<ViewportHyperlink>, Error> {
        let (cols, rows) = self.size()?;
        let cols = cols.min(max_cols);
        let rows = rows.min(max_rows);
        if cols == 0 || rows == 0 {
            return Ok(Vec::new());
        }
        let mut out: Vec<ViewportHyperlink> = Vec::new();
        for y in 0..rows {
            let mut grid_ref = self.viewport_grid_ref(0, u32::from(y))?;
            if !row_has_hyperlink(&grid_ref)? {
                continue;
            }
            let mut prev_wide_linked = false;
            for x in 0..cols {
                grid_ref.x = x;
                let (has_link, wide) = cell_hyperlink_and_wide(&grid_ref)?;
                if has_link {
                    if let Some(uri) = grid_ref_hyperlink_uri(&grid_ref)? {
                        if let Some(last) = out.last_mut()
                            && last.row == y
                            && last.end_col == x
                            && last.uri == uri
                        {
                            last.end_col = x + 1;
                        } else {
                            out.push(ViewportHyperlink {
                                row: y,
                                start_col: x,
                                end_col: x + 1,
                                uri,
                            });
                        }
                        prev_wide_linked = wide == Wide::Wide;
                        continue;
                    }
                } else if wide == Wide::SpacerTail && prev_wide_linked {
                    if let Some(last) = out.last_mut()
                        && last.row == y
                        && last.end_col == x
                    {
                        last.end_col = x + 1;
                    }
                    prev_wide_linked = false;
                    continue;
                }
                prev_wide_linked = false;
            }
        }
        Ok(out)
    }

    /// OSC 8 hyperlink URI at viewport `(col, row)`, if any. Clicking the
    /// trailing half of a wide glyph resolves to its leading cell's URI.
    pub fn hyperlink_at_viewport(&self, col: u16, row: u16) -> Option<String> {
        let (cols, rows) = self.size().ok()?;
        if col >= cols || row >= rows {
            return None;
        }
        let mut grid_ref = self.viewport_grid_ref(col, u32::from(row)).ok()?;
        if let Ok(Some(uri)) = grid_ref_hyperlink_uri(&grid_ref) {
            return Some(uri);
        }
        if col > 0
            && cell_hyperlink_and_wide(&grid_ref).ok().map(|(_, w)| w) == Some(Wide::SpacerTail)
        {
            grid_ref.x = col - 1;
            return grid_ref_hyperlink_uri(&grid_ref).ok().flatten();
        }
        None
    }

    /// Reconstructs the soft-wrapped logical line containing viewport
    /// `(col, row)` along with the UTF-8 byte offset of the clicked cell.
    /// Returns `None` when the clicked coordinates fall outside the
    /// viewport or on an empty trailing area past the line's text.
    pub fn viewport_logical_line_at(
        &self,
        col: u16,
        row: u16,
    ) -> Result<Option<(String, usize)>, Error> {
        let (cols, rows) = self.size()?;
        if col >= cols || row >= rows {
            return Ok(None);
        }
        let offset = self
            .scrollbar()
            .and_then(|bar| usize::try_from(bar.offset).ok())
            .unwrap_or(0);
        let target_abs = offset.saturating_add(usize::from(row));
        let win_start = target_abs.saturating_sub(MAX_WRAP_LOOKAROUND);
        let win_end = target_abs
            .saturating_add(MAX_WRAP_LOOKAROUND)
            .saturating_add(1);
        let slice = self.screen_text_rows_range(win_start, win_end)?;
        let Some(rel) = target_abs.checked_sub(win_start) else {
            return Ok(None);
        };
        if rel >= slice.len() {
            return Ok(None);
        }
        let mut start = rel;
        while start > 0 && slice[start].wrap_continuation {
            start -= 1;
        }
        let mut end = rel;
        while end + 1 < slice.len() && slice[end].soft_wrapped {
            end += 1;
        }
        let mut text = String::new();
        let mut clicked_byte: Option<usize> = None;
        for (idx, screen_row) in slice[start..=end].iter().enumerate() {
            let is_target_row = start + idx == rel;
            let mut last_head_byte: Option<usize> = None;
            for (x, cell) in screen_row.cells.iter().enumerate() {
                if matches!(cell.wide, Wide::SpacerTail | Wide::SpacerHead) {
                    if is_target_row && x == usize::from(col) && cell.wide == Wide::SpacerTail {
                        clicked_byte = last_head_byte;
                    }
                    continue;
                }
                let byte_pos = text.len();
                if is_target_row && x == usize::from(col) {
                    clicked_byte = Some(byte_pos);
                }
                last_head_byte = (cell.wide == Wide::Wide).then_some(byte_pos);
                let mut wrote = false;
                for &cp in &cell.graphemes {
                    if cp == KITTY_UNICODE_PLACEHOLDER {
                        continue;
                    }
                    if let Some(ch) = char::from_u32(cp) {
                        text.push(ch);
                        wrote = true;
                    }
                }
                if !wrote {
                    text.push(' ');
                }
            }
        }
        Ok(clicked_byte.map(|byte| (text, byte)))
    }

    fn viewport_grid_ref(&self, x: u16, y: u32) -> Result<ffi::GridRef, Error> {
        let mut grid_ref = ffi::GridRef {
            size: mem::size_of::<ffi::GridRef>(),
            ..Default::default()
        };
        unsafe {
            ok(ffi::ghostty_terminal_grid_ref(
                self.raw,
                viewport_point(x, y),
                &mut grid_ref,
            ))?;
        }
        Ok(grid_ref)
    }
}

fn row_has_hyperlink(grid_ref: &ffi::GridRef) -> Result<bool, Error> {
    let mut row: ffi::Row = 0;
    unsafe {
        ok(ffi::ghostty_grid_ref_row(grid_ref, &mut row))?;
    }
    let mut has = false;
    unsafe {
        ok(ffi::ghostty_row_get(
            row,
            ffi::ROW_DATA_HYPERLINK,
            (&raw mut has).cast(),
        ))?;
    }
    Ok(has)
}

fn cell_hyperlink_and_wide(grid_ref: &ffi::GridRef) -> Result<(bool, Wide), Error> {
    let mut raw: u64 = 0;
    unsafe {
        ok(ffi::ghostty_grid_ref_cell(grid_ref, &mut raw))?;
    }
    let mut has = false;
    let mut wide: i32 = ffi::WIDE_NARROW;
    unsafe {
        ok(ffi::ghostty_cell_get(
            raw,
            ffi::CELL_DATA_HAS_HYPERLINK,
            (&raw mut has).cast(),
        ))?;
        ok(ffi::ghostty_cell_get(
            raw,
            ffi::CELL_DATA_WIDE,
            (&raw mut wide).cast(),
        ))?;
    }
    let wide = match wide {
        ffi::WIDE_WIDE => Wide::Wide,
        ffi::WIDE_SPACER_TAIL => Wide::SpacerTail,
        ffi::WIDE_SPACER_HEAD => Wide::SpacerHead,
        _ => Wide::Narrow,
    };
    Ok((has, wide))
}

fn grid_ref_hyperlink_uri(grid_ref: &ffi::GridRef) -> Result<Option<String>, Error> {
    let mut stack = [0u8; 256];
    let mut len = 0usize;
    let rc = unsafe {
        ffi::ghostty_grid_ref_hyperlink_uri(grid_ref, stack.as_mut_ptr(), stack.len(), &mut len)
    };
    if rc == ffi::SUCCESS {
        if len == 0 {
            return Ok(None);
        }
        return Ok(Some(match std::str::from_utf8(&stack[..len]) {
            Ok(s) => s.to_owned(),
            Err(_) => String::from_utf8_lossy(&stack[..len]).into_owned(),
        }));
    }
    if rc != ffi::OUT_OF_SPACE || len == 0 {
        return Err(Error::Ghostty(rc));
    }
    let mut buf = vec![0u8; len];
    unsafe {
        ok(ffi::ghostty_grid_ref_hyperlink_uri(
            grid_ref,
            buf.as_mut_ptr(),
            buf.len(),
            &mut len,
        ))?;
    }
    buf.truncate(len);
    Ok(Some(String::from_utf8(buf).unwrap_or_else(|e| {
        String::from_utf8_lossy(e.as_bytes()).into_owned()
    })))
}
