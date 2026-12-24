// Derived from herdr src/kitty_graphics.rs `clipped_placement` and
// src/kitty_graphics/surface.rs `piece_source_span` (Apache-2.0).
//! Crops a placement to the pane that shows it, and to the pieces an
//! overlay leaves visible.

use super::Wanted;
use super::occlusion::GridPiece;

/// The part of a placement that shows inside its pane, in screen cells
/// and source pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Clipped {
    pub x: u16,
    pub y: u16,
    pub cols: u32,
    pub rows: u32,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub x_offset: u32,
    pub y_offset: u32,
}

/// `None` when nothing of the placement shows.
pub(super) fn clip(wanted: &Wanted) -> Option<Clipped> {
    let (area, p) = (wanted.area, &wanted.placement);
    if area.width == 0 || area.height == 0 || p.cols == 0 || p.rows == 0 {
        return None;
    }
    // A placement that starts left of or above the pane loses those cells.
    let left_clip = p.col.min(0).unsigned_abs();
    let top_clip = p.row.min(0).unsigned_abs();
    let col = p.col.max(0) as u32;
    let row = p.row.max(0) as u32;
    if col >= u32::from(area.width) || row >= u32::from(area.height) {
        return None;
    }
    let visible_cols = p
        .cols
        .saturating_sub(left_clip)
        .min(u32::from(area.width) - col);
    let visible_rows = p
        .rows
        .saturating_sub(top_clip)
        .min(u32::from(area.height) - row);
    if visible_cols == 0 || visible_rows == 0 {
        return None;
    }

    let (cell_w, cell_h) = wanted.cell;
    let (image_w, image_h) = (wanted.image.width, wanted.image.height);
    let source_w = if p.source_width == 0 {
        image_w
    } else {
        p.source_width
    };
    let source_h = if p.source_height == 0 {
        image_h
    } else {
        p.source_height
    };
    let pixel_w = p.pixel_width.max(p.cols.saturating_mul(cell_w)).max(1);
    let pixel_h = p.pixel_height.max(p.rows.saturating_mul(cell_h)).max(1);

    let source_x = p.source_x + scale(left_clip.saturating_mul(cell_w), source_w, pixel_w);
    let source_y = p.source_y + scale(top_clip.saturating_mul(cell_h), source_h, pixel_h);
    let source_width = scale(visible_cols.saturating_mul(cell_w), source_w, pixel_w)
        .max(1)
        .min(image_w.saturating_sub(source_x));
    let source_height = scale(visible_rows.saturating_mul(cell_h), source_h, pixel_h)
        .max(1)
        .min(image_h.saturating_sub(source_y));
    if source_width == 0 || source_height == 0 {
        return None;
    }
    Some(Clipped {
        x: area.x + col as u16,
        y: area.y + row as u16,
        cols: visible_cols,
        rows: visible_rows,
        source_x,
        source_y,
        // Zero means "to the edge" in the protocol, which saves the bytes.
        source_width: if source_x == 0 && source_width == image_w {
            0
        } else {
            source_width
        },
        source_height: if source_y == 0 && source_height == image_h {
            0
        } else {
            source_height
        },
        // Pixel offsets inside the first cell only apply to an uncropped edge.
        x_offset: if left_clip == 0 { p.x_offset } else { 0 },
        y_offset: if top_clip == 0 { p.y_offset } else { 0 },
    })
}

fn scale(value: u32, source: u32, dest: u32) -> u32 {
    (u64::from(value) * u64::from(source) / u64::from(dest.max(1))).min(u64::from(u32::MAX)) as u32
}

/// Crops `clipped` to `piece`, a cell rectangle inside its grid. A whole
/// piece keeps `clipped` unchanged so an unoccluded frame sends the same
/// bytes as before.
pub(super) fn piece(
    clipped: Clipped,
    piece: GridPiece,
    cell: (u32, u32),
    image: (u32, u32),
) -> Clipped {
    if piece.col == 0 && piece.row == 0 && piece.cols == clipped.cols && piece.rows == clipped.rows
    {
        return clipped;
    }
    let source_width = if clipped.source_width == 0 {
        image.0
    } else {
        clipped.source_width
    };
    let source_height = if clipped.source_height == 0 {
        image.1
    } else {
        clipped.source_height
    };
    let (source_x, source_width) = piece_source_span(
        piece.col,
        piece.cols,
        clipped.cols,
        cell.0,
        clipped.x_offset,
        source_width,
    );
    let (source_y, source_height) = piece_source_span(
        piece.row,
        piece.rows,
        clipped.rows,
        cell.1,
        clipped.y_offset,
        source_height,
    );
    Clipped {
        x: clipped.x.saturating_add(piece.col as u16),
        y: clipped.y.saturating_add(piece.row as u16),
        cols: piece.cols,
        rows: piece.rows,
        source_x: clipped.source_x.saturating_add(source_x),
        source_y: clipped.source_y.saturating_add(source_y),
        source_width,
        source_height,
        x_offset: if piece.col == 0 { clipped.x_offset } else { 0 },
        y_offset: if piece.row == 0 { clipped.y_offset } else { 0 },
    }
}

/// Maps a piece's cells onto the source pixels shown there. The leading
/// pixel offset shrinks the image inside its cells, and cuts use absolute
/// boundaries so adjacent pieces share exact source edges.
fn piece_source_span(
    start_cell: u32,
    cells: u32,
    total_cells: u32,
    cell_px: u32,
    offset: u32,
    source_len: u32,
) -> (u32, u32) {
    let display = u64::from(total_cells) * u64::from(cell_px);
    let offset = u64::from(offset).min(display.saturating_sub(1));
    let edge = |cell: u32| {
        let pixel = (u64::from(cell) * u64::from(cell_px)).max(offset);
        ((pixel - offset) * u64::from(source_len) / (display - offset).max(1)) as u32
    };
    let start = edge(start_cell);
    let end = edge(start_cell + cells);
    if end > start {
        (start, end - start)
    } else {
        // An upscaled sliver still needs one source pixel; zero means "whole image".
        (start.min(source_len.saturating_sub(1)), 1)
    }
}
