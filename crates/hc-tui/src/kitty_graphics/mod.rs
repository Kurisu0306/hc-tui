// Derived from herdr src/kitty_graphics.rs (Apache-2.0).
//! Inline images for the host terminal. A pane's VT stores what its
//! program draws; each frame this module turns the visible placements into
//! kitty graphics commands for the host: upload pixels once, place them at
//! the pane's cells, retain recently scrolled-off images in a bounded LRU,
//! deduplicate identical uploads by content digest, and compress large raw
//! uploads with zlib (`o=z`).
//!
//! The host terminal draws the pixels. Placements are clipped to their
//! pane and cropped around every overlay composited above it.

mod clip;
mod encode;
#[cfg(test)]
mod encode_tests;
mod host;
mod occlusion;
#[cfg(test)]
mod occlusion_host_tests;
mod sha256;
#[cfg(test)]
mod tests;

use hc_vt::{KittyImageInfo, KittyPlacement};
use ratatui::layout::Rect;

pub(crate) use host::HostGraphics;
pub(crate) use occlusion::Occlusion;

/// One placement a pane wants shown this frame.
#[derive(Debug, Clone)]
pub(crate) struct Wanted {
    /// Identifies the pane, so two panes may reuse the same program ids.
    pub pane: String,
    /// The pane's content rectangle on the host screen.
    pub area: Rect,
    /// Host cell size in pixels, as the pane's VT scales placements.
    pub cell: (u32, u32),
    pub image: KittyImageInfo,
    pub placement: KittyPlacement,
    /// The VT reports a program's anonymous placements and its explicit
    /// ones through one id space, so two placements of an image can share
    /// an id. This numbers the placements that share one, from 0.
    pub duplicate: u32,
    /// True for a placement drawn by an overlay itself (the file preview
    /// image), which earlier occlusion regions do not cover.
    pub overlay_content: bool,
}

/// `bytes` without the kitty graphics answers (`ESC _ G … ESC \`) in it.
/// Without `automatic_input`, answers travel as ordinary input; a graphics
/// answer there would type itself into the program.
pub(crate) fn without_graphics_answers(bytes: &[u8]) -> Vec<u8> {
    const START: &[u8] = b"\x1b_G";
    const END: &[u8] = b"\x1b\\";
    let mut kept = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some(start) = find(rest, START) {
        let Some(len) = find(&rest[start..], END) else {
            break;
        };
        kept.extend_from_slice(&rest[..start]);
        rest = &rest[start + len + END.len()..];
    }
    kept.extend_from_slice(rest);
    kept
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The placements a pane's VT shows now, ready for [`HostGraphics::encode_into`].
/// A VT that cannot report them contributes none, so its images leave the
/// screen rather than linger stale.
pub(crate) fn collect(out: &mut Vec<Wanted>, pane: &str, area: Rect, vt: &hc_vt::Vt) {
    let Ok(placements) = vt.kitty_placements() else {
        return;
    };
    let duplicates = duplicate_numbers(&placements);
    for (placement, duplicate) in placements.into_iter().zip(duplicates) {
        let Some(image) = vt.kitty_image_info(placement.image_id) else {
            continue;
        };
        out.push(Wanted {
            pane: pane.to_owned(),
            area,
            cell: vt.cell_px(),
            image,
            placement,
            duplicate,
            overlay_content: false,
        });
    }
}

/// For each placement, its number among the placements with the same image
/// and placement id. The VT does not say which is which, so they are
/// numbered by geometry: a placement keeps its number until it moves.
///
/// ceiling: a placement that moves past a same-id sibling swaps numbers with
/// it and costs one extra `place` command.
fn duplicate_numbers(placements: &[KittyPlacement]) -> Vec<u32> {
    let mut order: Vec<usize> = (0..placements.len()).collect();
    order.sort_by_key(|&at| {
        let p = &placements[at];
        (
            p.image_id,
            p.placement_id,
            p.z,
            p.row,
            p.col,
            p.cols,
            p.rows,
            p.x_offset,
            p.y_offset,
            p.source_x,
            p.source_y,
        )
    });
    let mut numbers = vec![0; placements.len()];
    let mut previous: Option<(u32, u32)> = None;
    let mut next = 0;
    for at in order {
        let id = (placements[at].image_id, placements[at].placement_id);
        next = if previous == Some(id) { next + 1 } else { 0 };
        previous = Some(id);
        numbers[at] = next;
    }
    numbers
}
