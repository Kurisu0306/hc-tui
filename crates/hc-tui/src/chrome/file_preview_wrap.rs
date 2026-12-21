//! Soft-wrapping layout for the Quick Preview modal (width-adaptive,
//! Unicode/CJK-safe, tab-aware, preserving exact raw byte offsets for search
//! match highlighting and visual-row <-> logical-line mapping).

use unicode_width::UnicodeWidthChar;

/// Tab stop width used when expanding tabs inside the code preview.
pub(super) const TAB_WIDTH: usize = 4;

/// One visual slice of a logical file line after soft-wrapping to `max_width`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WrapSegment {
    pub byte_start: usize,
    pub byte_end: usize,
    /// Visual column offset in the logical line (after tab expansion) where
    /// this segment begins, so tab stops stay aligned across wrapped rows.
    pub col_start: usize,
}

/// One visual row in the wrapped preview viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WrappedRow {
    pub line_idx: usize,
    pub is_first: bool,
    pub segment: WrapSegment,
}

/// Resolved wrapped layout for one render pass.
pub(crate) struct WrappedLayout {
    pub rows: Vec<WrappedRow>,
    pub needs_scrollbar: bool,
    pub content_w: u16,
    pub num_digits: usize,
    pub gutter_w: u16,
    pub code_w: usize,
}

/// Computes the line-number digit count and gutter column width for a preview.
pub(crate) fn gutter_metrics(
    first_line: usize,
    total_lines: usize,
    loaded_len: usize,
    content_w: u16,
) -> (usize, u16) {
    let max_line_no = first_line
        .saturating_add(loaded_len.saturating_sub(1))
        .max(total_lines)
        .max(1);
    let num_digits = max_line_no.to_string().len().max(3);
    let gutter_w = u16::try_from(num_digits + 3)
        .unwrap_or(8)
        .min(content_w.saturating_sub(4));
    (num_digits, gutter_w)
}

/// Splits `raw` into contiguous visual segments fitting within `max_width`
/// terminal cells, preferring a trailing space break in the second half of a
/// row for readable prose while filling full width for CJK text and long paths.
pub(crate) fn wrap_line(raw: &str, max_width: usize) -> Vec<WrapSegment> {
    if max_width == 0 || raw.is_empty() {
        return vec![WrapSegment {
            byte_start: 0,
            byte_end: 0,
            col_start: 0,
        }];
    }
    let mut out = Vec::new();
    let mut seg_start = 0usize;
    let mut seg_col_start = 0usize;
    let mut logical_col = 0usize;
    let mut row_col = 0usize;
    // (byte_after_space, logical_col_after_space, row_col_after_space)
    let mut last_break: Option<(usize, usize, usize)> = None;

    for (byte_idx, ch) in raw.char_indices() {
        if ch == '\t' {
            let spaces = TAB_WIDTH - (logical_col % TAB_WIDTH);
            if row_col >= max_width {
                out.push(WrapSegment {
                    byte_start: seg_start,
                    byte_end: byte_idx,
                    col_start: seg_col_start,
                });
                seg_start = byte_idx;
                seg_col_start = logical_col;
                row_col = 0;
            }
            let drawn = spaces.min(max_width.saturating_sub(row_col));
            row_col += drawn;
            logical_col += spaces;
            last_break = Some((byte_idx + 1, logical_col, row_col));
            continue;
        }
        if ch.is_control() {
            continue;
        }
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if cw == 0 {
            continue;
        }
        if row_col > 0 && row_col + cw > max_width {
            if let Some((brk_byte, brk_logical, brk_row)) = last_break
                && brk_byte > seg_start
                && brk_byte <= byte_idx
                && brk_row >= max_width / 2
                && (row_col - brk_row) + cw <= max_width
            {
                out.push(WrapSegment {
                    byte_start: seg_start,
                    byte_end: brk_byte,
                    col_start: seg_col_start,
                });
                seg_start = brk_byte;
                seg_col_start = brk_logical;
                row_col -= brk_row;
                last_break = None;
            } else {
                out.push(WrapSegment {
                    byte_start: seg_start,
                    byte_end: byte_idx,
                    col_start: seg_col_start,
                });
                seg_start = byte_idx;
                seg_col_start = logical_col;
                row_col = 0;
                last_break = None;
            }
        }
        row_col += cw;
        logical_col += cw;
        if ch == ' ' {
            last_break = Some((byte_idx + 1, logical_col, row_col));
        }
    }

    if seg_start < raw.len() || out.is_empty() {
        out.push(WrapSegment {
            byte_start: seg_start,
            byte_end: raw.len(),
            col_start: seg_col_start,
        });
    }
    out
}

/// Builds the full wrapped visual-row layout for `lines`, resolving scrollbar
/// visibility monotonically without width oscillation.
pub(crate) fn build_wrapped_layout(
    lines: &[String],
    first_line: usize,
    total_lines: usize,
    body_width: u16,
    viewport_rows: usize,
) -> WrappedLayout {
    let (num_digits_full, gutter_full) =
        gutter_metrics(first_line, total_lines, lines.len(), body_width);
    let code_w_full = usize::from(body_width.saturating_sub(gutter_full));
    let rows_full = collect_rows(lines, code_w_full);
    if rows_full.len() <= viewport_rows {
        return WrappedLayout {
            rows: rows_full,
            needs_scrollbar: false,
            content_w: body_width,
            num_digits: num_digits_full,
            gutter_w: gutter_full,
            code_w: code_w_full,
        };
    }
    let content_w = body_width.saturating_sub(1);
    let (num_digits, gutter_w) = gutter_metrics(first_line, total_lines, lines.len(), content_w);
    let code_w = usize::from(content_w.saturating_sub(gutter_w));
    let rows = if code_w == code_w_full {
        rows_full
    } else {
        collect_rows(lines, code_w)
    };
    WrappedLayout {
        rows,
        needs_scrollbar: true,
        content_w,
        num_digits,
        gutter_w,
        code_w,
    }
}

fn collect_rows(lines: &[String], code_w: usize) -> Vec<WrappedRow> {
    let mut rows = Vec::with_capacity(lines.len());
    for (line_idx, raw) in lines.iter().enumerate() {
        for (seg_idx, segment) in wrap_line(raw, code_w).into_iter().enumerate() {
            rows.push(WrappedRow {
                line_idx,
                is_first: seg_idx == 0,
                segment,
            });
        }
    }
    rows
}

/// Maps a logical `(line_idx, optional byte_offset)` to `(visual_row, total_rows)`
/// under the exact same wrapped layout that rendering uses.
pub(crate) fn visual_row_for_location(
    lines: &[String],
    first_line: usize,
    total_lines: usize,
    line_idx: usize,
    byte_offset: Option<usize>,
    body_width: u16,
    viewport_rows: usize,
) -> (usize, usize) {
    let layout = build_wrapped_layout(lines, first_line, total_lines, body_width, viewport_rows);
    let total = layout.rows.len();
    if total == 0 {
        return (0, 0);
    }
    let clamped_line = line_idx.min(lines.len().saturating_sub(1));
    let target = layout
        .rows
        .iter()
        .position(|row| {
            row.line_idx == clamped_line
                && match byte_offset {
                    Some(byte) => {
                        (byte >= row.segment.byte_start && byte < row.segment.byte_end)
                            || (row.segment.byte_start == row.segment.byte_end && byte == 0)
                    }
                    None => row.is_first,
                }
        })
        .or_else(|| {
            layout
                .rows
                .iter()
                .position(|row| row.line_idx == clamped_line)
        })
        .unwrap_or(0);
    (target, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_line_breaks_long_ascii_at_word_boundary_and_preserves_bytes() {
        let line = "alpha beta gamma delta epsilon";
        let segs = wrap_line(line, 12);
        assert!(segs.len() >= 3);
        let rejoined: String = segs
            .iter()
            .map(|s| &line[s.byte_start..s.byte_end])
            .collect();
        assert_eq!(rejoined, line);
        assert_eq!(&line[segs[0].byte_start..segs[0].byte_end], "alpha beta ");
    }

    #[test]
    fn wrap_line_wraps_cjk_without_splitting_double_width_glyphs() {
        // Ten 2-cell CJK ideographs (20 display cells total).
        let line =
            "\u{4e00}\u{4e8c}\u{4e09}\u{56db}\u{4e94}\u{516d}\u{4e03}\u{516b}\u{4e5d}\u{5341}";
        // Width 7 fits at most 3 wide chars (6 cells), never overflowing cell 7.
        let segs = wrap_line(line, 7);
        assert!(segs.len() > 1);
        for seg in &segs {
            let slice = &line[seg.byte_start..seg.byte_end];
            let width: usize = slice
                .chars()
                .map(|c| UnicodeWidthChar::width(c).unwrap_or(0))
                .sum();
            assert!(width <= 7, "segment {slice:?} exceeded width 7 ({width})");
        }
        let rejoined: String = segs
            .iter()
            .map(|s| &line[s.byte_start..s.byte_end])
            .collect();
        assert_eq!(rejoined, line);
    }

    #[test]
    fn wrap_line_handles_empty_and_unbroken_paths() {
        let empty = wrap_line("", 20);
        assert_eq!(empty.len(), 1);
        assert_eq!((empty[0].byte_start, empty[0].byte_end), (0, 0));

        let path = "/home/user/very/long/unbroken/path/to/source_file.rs";
        let segs = wrap_line(path, 16);
        assert_eq!(segs.len(), 4);
        assert_eq!(
            &path[segs[0].byte_start..segs[0].byte_end],
            "/home/user/very/"
        );
        let rejoined: String = segs
            .iter()
            .map(|s| &path[s.byte_start..s.byte_end])
            .collect();
        assert_eq!(rejoined, path);
    }
}
