// Derived from herdr src/kitty_graphics/surface.rs (Apache-2.0).
//! Crops inline images around overlays composited over the pane surface.
//! Each overlay covers its painted cells; a placement splits into the cell
//! rectangles no overlay touches. When cropping would add more pieces than
//! the frame budget allows, every touched image is hidden whole.

use ratatui::layout::Rect;

/// Extra placements one frame may add by cropping around overlays. Beyond
/// it, the frame hides touched images whole so the host encoder stays cheap.
pub(super) const MAX_EXTRA_CROP_PIECES: usize = 32;

/// Rectangles of everything painted over the pane surface this frame, in
/// paint order.
#[derive(Debug, Default)]
pub(crate) struct Occlusion {
    regions: Vec<Rect>,
    /// First region of the topmost popup/overlay content (for example the
    /// file preview modal); placements that belong to that content ignore
    /// the regions before it.
    popup_start: usize,
}

/// A clipped placement's cell grid on the host screen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlacementCells {
    pub x: u16,
    pub y: u16,
    pub cols: u32,
    pub rows: u32,
    /// True for a placement drawn by an overlay itself, which earlier
    /// occlusion regions do not cover.
    pub overlay_content: bool,
}

impl Occlusion {
    /// Covers `rect`; empty rectangles cover nothing.
    pub(crate) fn cover(&mut self, rect: Rect) {
        if !rect.is_empty() {
            self.regions.push(rect);
        }
    }

    /// Covers a popup's own rectangle and starts its content scope: a
    /// placement drawn inside the popup ignores every region before it.
    pub(crate) fn start_popup(&mut self, rect: Rect) {
        self.cover(rect);
        self.popup_start = self.regions.len();
    }

    /// Visible pieces for each placement in a frame. When cropping would
    /// exceed the frame's piece budget, touched images are hidden whole
    /// instead.
    pub(crate) fn frame_pieces(&self, placements: &[PlacementCells]) -> Vec<Vec<GridPiece>> {
        let mut extra_budget = MAX_EXTRA_CROP_PIECES;
        let mut pieces = Vec::with_capacity(placements.len());
        for placement in placements {
            let Some(found) = self.visible_pieces(placement, extra_budget + 1) else {
                return placements
                    .iter()
                    .map(|placement| {
                        if self.uncropped(placement) {
                            vec![GridPiece::whole(placement)]
                        } else {
                            Vec::new()
                        }
                    })
                    .collect();
            };
            extra_budget -= found.len().saturating_sub(1);
            pieces.push(found);
        }
        pieces
    }

    /// True when cropping leaves the placement whole: no overlay touched
    /// it. One piece within a 1-piece limit means exactly the whole grid.
    fn uncropped(&self, placement: &PlacementCells) -> bool {
        let whole = vec![GridPiece::whole(placement)];
        self.visible_pieces(placement, 1).as_ref() == Some(&whole)
    }

    /// Splits a placement's cell grid into the rectangles no overlay
    /// touches, or returns `None` when that would take more than `limit`
    /// pieces.
    fn visible_pieces(&self, placement: &PlacementCells, limit: usize) -> Option<Vec<GridPiece>> {
        let regions = if placement.overlay_content {
            &self.regions[self.popup_start..]
        } else {
            &self.regions
        };
        let mut pieces = vec![GridPiece::whole(placement)];
        // Pixel offsets shrink an image inside its cells, so cell overlap is exact.
        let x = u32::from(placement.x);
        let y = u32::from(placement.y);
        let covered_span = |start: u16, end: u16, image_start: u32, len: u32| {
            let first = u32::from(start).saturating_sub(image_start);
            let last = u32::from(end).saturating_sub(image_start).min(len);
            (first < last).then_some((first, last))
        };
        for rect in regions {
            let Some((col_start, col_end)) = covered_span(rect.x, rect.right(), x, placement.cols)
            else {
                continue;
            };
            let Some((row_start, row_end)) = covered_span(rect.y, rect.bottom(), y, placement.rows)
            else {
                continue;
            };
            pieces = pieces
                .into_iter()
                .flat_map(|piece| piece.subtract(col_start, col_end, row_start, row_end))
                .collect();
            if pieces.is_empty() {
                return Some(pieces);
            }
            if pieces.len() > limit {
                return None;
            }
        }
        Some(pieces)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GridPiece {
    pub col: u32,
    pub row: u32,
    pub cols: u32,
    pub rows: u32,
}

impl GridPiece {
    fn whole(placement: &PlacementCells) -> Self {
        Self {
            col: 0,
            row: 0,
            cols: placement.cols,
            rows: placement.rows,
        }
    }

    fn subtract(self, col_start: u32, col_end: u32, row_start: u32, row_end: u32) -> Vec<Self> {
        let right = self.col + self.cols;
        let bottom = self.row + self.rows;
        if col_end <= self.col || col_start >= right || row_end <= self.row || row_start >= bottom {
            return vec![self];
        }
        let middle_top = row_start.max(self.row);
        let middle_bottom = row_end.min(bottom);
        [
            (self.col, self.row, right, middle_top),
            (self.col, middle_bottom, right, bottom),
            (self.col, middle_top, col_start.max(self.col), middle_bottom),
            (col_end.min(right), middle_top, right, middle_bottom),
        ]
        .into_iter()
        .filter(|(left, top, right, bottom)| left < right && top < bottom)
        .map(|(left, top, right, bottom)| Self {
            col: left,
            row: top,
            cols: right - left,
            rows: bottom - top,
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(x: u16, y: u16, cols: u32, rows: u32) -> PlacementCells {
        PlacementCells {
            x,
            y,
            cols,
            rows,
            overlay_content: false,
        }
    }

    fn whole(cols: u32, rows: u32) -> Vec<GridPiece> {
        vec![GridPiece {
            col: 0,
            row: 0,
            cols,
            rows,
        }]
    }

    #[test]
    fn a_placement_under_no_overlay_stays_whole() {
        let placement = cells(10, 5, 4, 2);
        let occlusion = Occlusion::default();
        assert_eq!(occlusion.frame_pieces(&[placement]), vec![whole(4, 2)]);
    }

    #[test]
    fn an_overlay_splits_a_placement_at_cell_boundaries() {
        let placement = cells(10, 5, 8, 4);
        let mut occlusion = Occlusion::default();
        // A 2x2 cover in the middle leaves top, bottom, left and right pieces.
        occlusion.cover(Rect::new(13, 6, 2, 2));
        let pieces = occlusion.frame_pieces(&[placement]).remove(0);
        assert_eq!(pieces.len(), 4, "{pieces:?}");
        // Every piece lies inside the placement and avoids the covered cells.
        let mut cells_kept = 0;
        for piece in &pieces {
            assert!(piece.col + piece.cols <= 8);
            assert!(piece.row + piece.rows <= 4);
            assert!(
                piece.col + piece.cols <= 3
                    || piece.col >= 5
                    || piece.row + piece.rows <= 1
                    || piece.row >= 3,
                "piece overlaps cover: {piece:?}"
            );
            cells_kept += piece.cols * piece.rows;
        }
        assert_eq!(cells_kept, 8 * 4 - 4);
    }

    #[test]
    fn a_placement_fully_covered_has_no_pieces() {
        let placement = cells(10, 5, 4, 2);
        let mut occlusion = Occlusion::default();
        occlusion.cover(Rect::new(9, 4, 6, 4));
        assert!(occlusion.frame_pieces(&[placement]).remove(0).is_empty());
    }

    #[test]
    fn a_cover_touching_only_the_corner_crops_nothing() {
        let placement = cells(11, 7, 4, 2);
        let mut occlusion = Occlusion::default();
        occlusion.cover(Rect::new(15, 9, 1, 1));
        assert_eq!(occlusion.frame_pieces(&[placement]), vec![whole(4, 2)]);
    }

    #[test]
    fn empty_cover_rects_are_ignored() {
        let placement = cells(11, 7, 4, 2);
        let mut occlusion = Occlusion::default();
        occlusion.cover(Rect::new(11, 7, 0, 1));
        assert_eq!(occlusion.frame_pieces(&[placement]), vec![whole(4, 2)]);
    }

    #[test]
    fn overlay_content_ignores_regions_before_its_popup_start() {
        let mut occlusion = Occlusion::default();
        occlusion.cover(Rect::new(0, 0, 20, 10));
        occlusion.start_popup(Rect::new(5, 2, 10, 6));
        let content = PlacementCells {
            x: 8,
            y: 4,
            cols: 4,
            rows: 2,
            overlay_content: true,
        };
        // Regions before the popup (the full-screen cover and the popup
        // rectangle itself) do not crop the popup's own content.
        assert_eq!(occlusion.frame_pieces(&[content]), vec![whole(4, 2)]);
        // A region added after the popup does.
        occlusion.cover(Rect::new(9, 4, 1, 1));
        let pieces = occlusion.frame_pieces(&[content]).remove(0);
        assert!(pieces.iter().all(|piece| piece
            != &GridPiece {
                col: 0,
                row: 0,
                cols: 4,
                rows: 2,
            }));
    }

    #[test]
    fn exceeding_the_piece_budget_hides_every_touched_image_whole() {
        let big = cells(0, 0, 20, 20);
        let untouched = cells(30, 0, 4, 2);
        let mut occlusion = Occlusion::default();
        // Isolated single-cell covers split the big image into many pieces.
        for row in (0..20).step_by(2) {
            for col in (0..20).step_by(2) {
                occlusion.cover(Rect::new(col, row, 1, 1));
            }
        }
        let pieces = occlusion.frame_pieces(&[big, untouched]);
        assert!(
            pieces[0].is_empty(),
            "the touched image hides whole: {:?}",
            pieces[0]
        );
        assert_eq!(pieces[1], whole(4, 2), "an untouched image stays");
    }

    #[test]
    fn the_budget_counts_pieces_added_by_every_placement() {
        // Two placements each split by one cover into 2 pieces: 2 extra
        // pieces total, within the 32-piece budget.
        let a = cells(0, 0, 4, 2);
        let b = cells(10, 0, 4, 2);
        let mut occlusion = Occlusion::default();
        occlusion.cover(Rect::new(1, 0, 1, 2));
        occlusion.cover(Rect::new(11, 0, 1, 2));
        let pieces = occlusion.frame_pieces(&[a, b]);
        assert_eq!(pieces[0].len(), 2);
        assert_eq!(pieces[1].len(), 2);
    }
}
