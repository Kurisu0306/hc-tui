//! Occlusion cropping at the host-encoder level: placements split around
//! cover rects without re-uploading, restore whole, and hide when the crop
//! budget is exceeded. Shared fixtures live in `tests.rs`.

use ratatui::layout::Rect;

use super::tests::{load, placement, text, wanted};
use super::{HostGraphics, Occlusion, Wanted};

// ── Occlusion tests ──

/// A big image in a small area so occlusion cropping is easy to verify.
/// 20x10 cells at the AREA origin (10,5), a 40x40 source, 10x10 px cells.
fn big_wanted() -> Wanted {
    let mut w = wanted("p1", 1, placement(0, 0));
    w.placement.cols = 20;
    w.placement.rows = 10;
    w.placement.pixel_width = 200;
    w.placement.pixel_height = 100;
    w.placement.source_width = 40;
    w.placement.source_height = 40;
    w.image.width = 40;
    w.image.height = 40;
    w.cell = (10, 10);
    // The area must be big enough for the placement.
    w.area = Rect::new(10, 5, 20, 10);
    w
}

/// Overlay covering columns 4..8, rows 2..6 of the 20x10 big placement.
/// Screen position: placement starts at AREA (10,5), so col 4 is x=14,
/// row 2 is y=7. The cover rect is 4x4 cells.
fn mid_cover_occlusion() -> Occlusion {
    let mut occlusion = Occlusion::default();
    occlusion.cover(Rect::new(14, 7, 4, 4));
    occlusion
}

#[test]
fn an_overlay_crops_the_placement_around_itself_without_a_new_upload() {
    let mut host = HostGraphics::default();
    let w = big_wanted();
    host.encode_with_occlusion(std::slice::from_ref(&w), &Occlusion::default(), &mut load);

    let occlusion = mid_cover_occlusion();
    let out = text(host.encode_with_occlusion(std::slice::from_ref(&w), &occlusion, &mut load));
    // There must be at least two piece placements: top strip + bottom or sides.
    assert!(out.contains("a=p,i=10000,p=1,"), "first piece: {out:?}");
    assert!(out.contains("a=p,i=10000,p=2,"), "second piece: {out:?}");
    assert!(!out.contains("a=t,"), "cropping reuses the upload: {out:?}");
}

#[test]
fn closing_the_overlay_restores_the_whole_placement() {
    let mut host = HostGraphics::default();
    let w = big_wanted();
    host.encode_with_occlusion(std::slice::from_ref(&w), &Occlusion::default(), &mut load);

    let occlusion = mid_cover_occlusion();
    host.encode_with_occlusion(std::slice::from_ref(&w), &occlusion, &mut load);

    // Overlay closed: whole placement again.
    let out = text(host.encode_with_occlusion(&[w], &Occlusion::default(), &mut load));
    assert!(out.contains("a=p,i=10000,p=1,"), "re-placed: {out:?}");
    assert!(
        out.contains("a=d,d=i,i=10000,p=2,"),
        "extra piece deleted: {out:?}"
    );
    assert!(!out.contains("a=t,"), "no re-upload after restore: {out:?}");
}

#[test]
fn covering_the_whole_placement_hides_it_without_touching_the_image() {
    let mut host = HostGraphics::default();
    let w = big_wanted();
    host.encode_with_occlusion(std::slice::from_ref(&w), &Occlusion::default(), &mut load);

    // Cover everything: the placement vanishes but pixels stay cached.
    let mut occlusion = Occlusion::default();
    occlusion.cover(Rect::new(0, 0, 200, 100));
    let out = text(host.encode_with_occlusion(&[w], &occlusion, &mut load));
    assert!(
        out.contains("a=d,d=i,i=10000,p=1,"),
        "placement deleted: {out:?}"
    );
    assert!(!out.contains("d=I"), "pixels retained: {out:?}");
}

#[test]
fn crop_budget_exceeded_hides_the_touched_placement_whole() {
    let mut host = HostGraphics::default();
    let w = big_wanted();
    host.encode_with_occlusion(std::slice::from_ref(&w), &Occlusion::default(), &mut load);

    // Cover scattered single cells so many pieces form: rows 0..9, cols
    // 0,2,4,6,8 — that's 10 rows x 5 cols = 50 covered cells inside
    // the placement. The piece count explodes past the 32-extra budget.
    let mut occlusion = Occlusion::default();
    for row in 0..10u16 {
        for col in [0u16, 2, 4, 6, 8] {
            occlusion.cover(Rect::new(10 + col, 5 + row, 1, 1));
        }
    }
    let out = text(host.encode_with_occlusion(&[w], &occlusion, &mut load));
    assert!(
        out.contains("a=d,d=i,i=10000,p=1,"),
        "budget exceeded: placement hidden: {out:?}"
    );
    assert!(
        !out.contains("a=p,i=10000,"),
        "no placement visible: {out:?}"
    );
}

#[test]
fn overlay_content_ignores_regions_before_popup_start() {
    let mut host = HostGraphics::default();
    let mut w = big_wanted();
    w.overlay_content = true;

    // The preview modal covers its own area and starts a popup scope.
    let mut occlusion = Occlusion::default();
    occlusion.cover(Rect::new(10, 5, 20, 10)); // the modal body
    occlusion.start_popup(Rect::new(10, 5, 20, 10));

    let out = text(host.encode_with_occlusion(std::slice::from_ref(&w), &occlusion, &mut load));
    // The modal's own rect does not crop the preview image: it is
    // overlay content and ignores regions before popup_start.
    assert!(out.contains("a=t,"), "uploaded: {out:?}");
    assert!(out.contains("a=p,i=10000,p=1,"), "placed: {out:?}");

    // Now cover something *after* the popup start (e.g. a notice above
    // the preview): that does crop.
    occlusion.cover(Rect::new(10, 5, 5, 3));
    let out = text(host.encode_with_occlusion(&[w], &occlusion, &mut load));
    assert!(
        out.contains("a=p,i=10000,p=2,") || out.contains("a=p,i=10000,p=1,c=15,"),
        "cropped by post-popup cover: {out:?}"
    );
}

#[test]
fn corner_touching_cover_crops_nothing() {
    let mut host = HostGraphics::default();
    let w = big_wanted();
    let _ = host.encode_with_occlusion(std::slice::from_ref(&w), &Occlusion::default(), &mut load);

    // The placement spans screen cells x=10..29, y=5..14. A cover at
    // (30,15) touches only the corner — strictly outside, so no crop.
    let mut occlusion = Occlusion::default();
    occlusion.cover(Rect::new(30, 15, 1, 1));
    let out = text(host.encode_with_occlusion(&[w], &occlusion, &mut load));
    // Same pieces as before: no change commands (frame identical).
    assert!(
        out.is_empty() || !out.contains("a=p,"),
        "no crop from corner touch: {out:?}"
    );
}

#[test]
fn a_new_fully_occluded_image_uploads_nothing_and_allocates_nothing() {
    let mut host = HostGraphics::default();
    let w = big_wanted();

    // The very first frame already arrives fully covered: a brand-new
    // image that draws nothing must not be uploaded or allocated.
    let mut occlusion = Occlusion::default();
    occlusion.cover(Rect::new(0, 0, 200, 100));
    let out = text(host.encode_with_occlusion(std::slice::from_ref(&w), &occlusion, &mut load));
    assert_eq!(out, "", "hidden new arrivals emit no bytes: {out:?}");
    assert_eq!(
        host.counts(),
        (0, 0, 0),
        "no asset, no off-screen entry, no binding"
    );

    // Lifting the cover uploads and places the image normally: the skip
    // defers the upload instead of dropping the image.
    let out = text(host.encode_with_occlusion(&[w], &Occlusion::default(), &mut load));
    assert!(out.contains("a=t,"), "uploaded once visible: {out:?}");
    assert!(out.contains("a=p,i=10000,p=1,"), "placed: {out:?}");
}

#[test]
fn an_image_occluded_after_being_visible_keeps_its_offscreen_cache() {
    let mut host = HostGraphics::default();
    let w = big_wanted();
    host.encode_with_occlusion(std::slice::from_ref(&w), &Occlusion::default(), &mut load);

    // Slid fully under a cover: the placement goes, pixels stay cached.
    let mut occlusion = Occlusion::default();
    occlusion.cover(Rect::new(0, 0, 200, 100));
    let out = text(host.encode_with_occlusion(std::slice::from_ref(&w), &occlusion, &mut load));
    assert!(
        out.contains("a=d,d=i,i=10000,p=1,"),
        "placement deleted: {out:?}"
    );
    assert!(!out.contains("d=I"), "pixels retained: {out:?}");
    assert!(!out.contains("a=t,"), "no redundant upload: {out:?}");

    // Uncovering reuses the cached upload: occlusion must never cost a
    // re-upload for an image already resident on the host.
    let out = text(host.encode_with_occlusion(&[w], &Occlusion::default(), &mut load));
    // Placement ids count up monotonically per asset: the re-placement
    // gets p=2, but the image id is unchanged and nothing re-uploads.
    assert!(out.contains("a=p,i=10000,"), "re-placed: {out:?}");
    assert!(!out.contains("a=t,"), "cache reused: {out:?}");
}

#[test]
fn overlapping_cover_rects_produce_clean_pieces() {
    let mut host = HostGraphics::default();
    let w = big_wanted();
    host.encode_with_occlusion(std::slice::from_ref(&w), &Occlusion::default(), &mut load);

    // Two overlapping covers in the middle of the placement.
    let mut occlusion = Occlusion::default();
    occlusion.cover(Rect::new(14, 7, 4, 4));
    occlusion.cover(Rect::new(15, 8, 4, 4)); // overlaps the first

    let out = text(host.encode_with_occlusion(&[w], &occlusion, &mut load));
    // Should still produce cropped placements without corrupt geometry.
    assert!(out.contains("a=p,i=10000,"), "still visible: {out:?}");
}
