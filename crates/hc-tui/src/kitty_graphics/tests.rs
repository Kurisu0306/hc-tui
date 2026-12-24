//! What the host terminal receives for the images a pane's VT holds. The
//! expected bytes are written out by hand from the kitty graphics
//! protocol, not produced by the encoder.

use hc_vt::{KittyFormat, KittyImage, KittyImageInfo, KittyPlacement};
use ratatui::layout::Rect;

use super::host::{MAX_OFFSCREEN_BYTES, MAX_OFFSCREEN_IMAGES, MAX_SOURCE_ALIASES};
use super::{HostGraphics, Wanted};

const AREA: Rect = Rect {
    x: 10,
    y: 5,
    width: 20,
    height: 10,
};

const AREA_RIGHT: Rect = Rect {
    x: 40,
    y: 5,
    width: 20,
    height: 10,
};

fn image(id: u32, generation: u64) -> KittyImageInfo {
    KittyImageInfo {
        id,
        width: 2,
        height: 2,
        format: KittyFormat::Rgba,
        generation,
    }
}

/// A 4x2 cell placement of a 2x2 image, 10x20 pixel cells.
pub(super) fn placement(col: i32, row: i32) -> KittyPlacement {
    KittyPlacement {
        image_id: 7,
        placement_id: 0,
        z: 0,
        col,
        row,
        cols: 4,
        rows: 2,
        pixel_width: 40,
        pixel_height: 40,
        source_x: 0,
        source_y: 0,
        source_width: 2,
        source_height: 2,
        x_offset: 0,
        y_offset: 0,
    }
}

pub(super) fn wanted(pane: &str, generation: u64, placement: KittyPlacement) -> Wanted {
    Wanted {
        pane: pane.into(),
        area: AREA,
        cell: (10, 20),
        image: image(placement.image_id, generation),
        placement,
        duplicate: 0,
        overlay_content: false,
    }
}

/// Four RGBA pixels: red, green, blue, white. Base64 computed outside
/// the code under test.
const PIXELS_B64: &str = "/wAA/wD/AP8AAP///////w==";
const ALT_PIXELS: [u8; 16] = [
    0, 255, 255, 255, 255, 0, 255, 255, 255, 255, 0, 255, 16, 32, 48, 255,
];

pub(super) fn load(w: &Wanted) -> Option<KittyImage> {
    let data = vec![
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ];
    Some(KittyImage {
        info: w.image,
        data,
    })
}

fn load_alt(w: &Wanted) -> Option<KittyImage> {
    Some(KittyImage {
        info: w.image,
        data: ALT_PIXELS.to_vec(),
    })
}

pub(super) fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

#[test]
fn a_new_image_is_uploaded_then_placed_at_the_pane_cell() {
    let mut host = HostGraphics::default();
    let out = text(host.encode(&[wanted("p1", 1, placement(2, 1))], &mut load));
    // Pane origin (10,5) plus viewport cell (2,1) is screen column 13,
    // row 7 in one-based coordinates.
    let expected = format!(
        "\x1b_Ga=t,t=d,f=32,s=2,v=2,i=10000,q=2,m=0;{PIXELS_B64}\x1b\\\
         \x1b[7;13H\x1b_Ga=p,i=10000,p=1,c=4,r=2,z=0,C=1,q=2;\x1b\\"
    );
    assert_eq!(out, expected);
}

#[test]
fn an_unchanged_frame_sends_nothing() {
    let mut host = HostGraphics::default();
    let frame = [wanted("p1", 1, placement(2, 1))];
    host.encode(&frame, &mut load);
    assert!(host.encode(&frame, &mut load).is_empty());
}

#[test]
fn a_moved_placement_is_placed_again_without_a_new_upload() {
    let mut host = HostGraphics::default();
    host.encode(&[wanted("p1", 1, placement(2, 1))], &mut load);
    let out = text(host.encode(&[wanted("p1", 1, placement(2, 3))], &mut load));
    assert_eq!(
        out,
        "\x1b[9;13H\x1b_Ga=p,i=10000,p=1,c=4,r=2,z=0,C=1,q=2;\x1b\\"
    );
}

#[test]
fn scrolling_out_deletes_placement_retains_image_and_reuses_it_on_return() {
    let mut host = HostGraphics::default();
    let loads = std::cell::Cell::new(0usize);
    let mut counting_load = |w: &Wanted| {
        loads.set(loads.get() + 1);
        load(w)
    };
    let frame = [wanted("p1", 1, placement(2, 1))];
    let first = text(host.encode(&frame, &mut counting_load));
    assert!(first.contains("a=t,"), "{first:?}");
    assert_eq!(loads.get(), 1);

    // Off-screen: placement removed (`d=i`), pixels kept in off-screen LRU (no `d=I`).
    let hidden = text(host.encode(&[], &mut counting_load));
    assert_eq!(hidden, "\x1b_Ga=d,d=i,i=10000,p=1,q=2;\x1b\\");
    assert!(host.encode(&[], &mut counting_load).is_empty());

    // Scrolling back in reuses the cached upload with zero pixel reload or upload.
    for _ in 0..3 {
        let back = text(host.encode(&frame, &mut counting_load));
        assert!(!back.contains("a=t,"), "must not re-upload: {back:?}");
        assert!(back.contains("a=p,i=10000,"), "{back:?}");
        let gone = text(host.encode(&[], &mut counting_load));
        assert!(gone.contains("a=d,d=i,i=10000,"), "{gone:?}");
        assert!(!gone.contains("d=I"), "{gone:?}");
    }
    assert_eq!(
        loads.get(),
        1,
        "source cache hit should skip pixel loads too"
    );

    // `release_all` still frees the off-screen retained asset exactly once.
    assert_eq!(text(host.release_all()), "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\");
    assert!(host.release_all().is_empty());
}

#[test]
fn new_generation_with_changed_pixels_uploads_new_asset_and_replaces_placement() {
    let mut host = HostGraphics::default();
    host.encode(&[wanted("p1", 1, placement(2, 1))], &mut load);
    let out = text(host.encode(&[wanted("p1", 2, placement(2, 1))], &mut load_alt));
    assert!(
        out.contains("a=t,t=d,f=32,s=2,v=2,i=10001,q=2,m=0;"),
        "{out:?}"
    );
    assert!(out.contains("a=d,d=i,i=10000,p=1,q=2;"), "{out:?}");
    assert!(
        out.contains("a=p,i=10001,p=1,c=4,r=2,z=0,C=1,q=2;"),
        "{out:?}"
    );
    // Both live and off-screen assets are freed on release_all.
    let freed = text(host.release_all());
    assert_eq!(
        freed,
        "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\\x1b_Ga=d,d=I,i=10001,q=2;\x1b\\"
    );
}

#[test]
fn new_generation_with_identical_pixels_hits_content_cache_without_upload() {
    let mut host = HostGraphics::default();
    host.encode(&[wanted("p1", 1, placement(2, 1))], &mut load);
    let out = text(host.encode(&[wanted("p1", 2, placement(2, 1))], &mut load));
    assert!(
        out.is_empty(),
        "identical pixels at same geometry should emit nothing: {out:?}"
    );
}

#[test]
fn retransmitting_identical_pixels_under_1000_implicit_ids_uploads_once_and_bounds_aliases() {
    let mut host = HostGraphics::default();
    let mut uploads = 0usize;
    for id in 1u32..=1000 {
        let mut p = placement(2, 1);
        p.image_id = id;
        let out = text(host.encode(&[wanted("p1", u64::from(id), p)], &mut load));
        if out.contains("a=t,") {
            uploads += 1;
        }
    }
    assert_eq!(uploads, 1, "identical pixels must upload exactly once");
    let (assets, offscreen, sources) = host.counts();
    assert_eq!(assets, 1);
    assert_eq!(offscreen, 0);
    assert!(
        sources <= MAX_SOURCE_ALIASES,
        "source aliases grew to {sources} (max {MAX_SOURCE_ALIASES})"
    );
}

#[test]
fn non_overlapping_panes_share_identical_pixels_and_replace_independently() {
    let mut host = HostGraphics::default();
    let w1 = wanted("p1", 1, placement(0, 0));
    let mut w2 = wanted("p2", 1, placement(0, 0));
    w2.area = AREA_RIGHT;
    let out = text(host.encode(&[w1.clone(), w2.clone()], &mut load));
    assert_eq!(
        out.matches("a=t,").count(),
        1,
        "should share one upload: {out:?}"
    );
    assert!(out.contains("a=p,i=10000,p=1,"), "{out:?}");
    assert!(out.contains("a=p,i=10000,p=2,"), "{out:?}");

    // Replacing p1 with new pixels leaves p2's shared placement untouched.
    let w1_new = wanted("p1", 2, placement(0, 0));
    let out = text(host.encode(&[w1_new, w2], &mut |w| {
        if w.pane == "p1" { load_alt(w) } else { load(w) }
    }));
    assert!(out.contains("a=t,t=d,f=32,s=2,v=2,i=10001"), "{out:?}");
    assert!(out.contains("a=d,d=i,i=10000,p=1,q=2;"), "{out:?}");
    assert!(!out.contains("d=I,i=10000"), "p2 still uses 10000: {out:?}");
    assert!(out.contains("a=p,i=10001,p=1,"), "{out:?}");
}

#[test]
fn offscreen_lru_evicts_oldest_past_16_images_and_respects_64_mib_cap() {
    let mut host = HostGraphics::default();
    let make_unique = |id: u32| {
        let mut p = placement(0, 0);
        p.image_id = id;
        wanted("p1", u64::from(id), p)
    };
    let mut unique_load = |w: &Wanted| {
        let mut data = vec![0u8; 16];
        data[..4].copy_from_slice(&w.image.id.to_le_bytes());
        Some(KittyImage {
            info: w.image,
            data,
        })
    };

    // Push 17 distinct images off-screen one by one: the 17th evicts 10000.
    for id in 1..=(MAX_OFFSCREEN_IMAGES as u32 + 1) {
        host.encode(&[make_unique(id)], &mut unique_load);
        let hide = text(host.encode(&[], &mut unique_load));
        if id <= MAX_OFFSCREEN_IMAGES as u32 {
            assert!(!hide.contains("d=I"), "should retain image {id}: {hide:?}");
        } else {
            assert!(
                hide.contains("a=d,d=I,i=10000,q=2;"),
                "17th off-screen image should evict oldest 10000: {hide:?}"
            );
        }
    }
    assert_eq!(host.counts().1, MAX_OFFSCREEN_IMAGES);

    // Byte budget + visible exemption + single oversized immediate eviction.
    let mut host = HostGraphics::default();
    let half = MAX_OFFSCREEN_BYTES / 2;
    let w_a = make_unique(101);
    let w_b = make_unique(102);
    let w_c = make_unique(103);
    let mut load_sized = |w: &Wanted| {
        let len = match w.image.id {
            101 | 102 => half,
            103 => 16,
            _ => MAX_OFFSCREEN_BYTES + 4,
        };
        let mut data = vec![0u8; len];
        data[..4].copy_from_slice(&w.image.id.to_le_bytes());
        Some(KittyImage {
            info: w.image,
            data,
        })
    };
    // Exact 64 MiB (32 MiB + 32 MiB) fits off-screen without eviction.
    host.encode(&[w_a], &mut load_sized);
    assert!(!text(host.encode(&[], &mut load_sized)).contains("d=I"));
    host.encode(&[w_b], &mut load_sized);
    assert!(!text(host.encode(&[], &mut load_sized)).contains("d=I"));
    // Adding 16 more bytes pushes off-screen over 64 MiB -> evicts oldest (10000).
    host.encode(&[w_c], &mut load_sized);
    let evict = text(host.encode(&[], &mut load_sized));
    assert!(evict.contains("a=d,d=I,i=10000,q=2;"), "{evict:?}");

    // Single >64 MiB image stays alive while visible, evicted immediately when hidden.
    let w_huge = make_unique(200);
    let shown = text(host.encode(&[w_huge], &mut load_sized));
    assert!(shown.contains("a=t,"), "visible huge asset uploaded");
    assert!(
        !shown.contains("a=d,d=I,i=10003"),
        "visible asset exempt from cap"
    );
    let hidden = text(host.encode(&[], &mut load_sized));
    assert!(
        hidden.contains("a=d,d=I,i=10003,q=2;"),
        "oversized invisible asset must be evicted immediately: {hidden:?}"
    );
}

#[test]
fn large_images_upload_in_3072_byte_chunks() {
    let mut host = HostGraphics::default();
    let big = |w: &Wanted| {
        Some(KittyImage {
            info: w.image,
            data: vec![0; 3072 * 2 + 3],
        })
    };
    let out = text(host.encode(&[wanted("p1", 1, placement(0, 0))], &mut { big }));
    let chunk = "AAAA".repeat(1024); // 3072 zero bytes (< 16 KiB compress threshold)
    let expected_start = format!(
        "\x1b_Ga=t,t=d,f=32,s=2,v=2,i=10000,q=2,m=1;{chunk}\x1b\\\
         \x1b_Gm=1;{chunk}\x1b\\\x1b_Gm=0;AAAA\x1b\\"
    );
    assert!(out.starts_with(&expected_start), "{out:.200}");
}

#[test]
fn a_placement_scrolled_partly_above_the_pane_is_cropped_to_what_shows() {
    let mut host = HostGraphics::default();
    // A 3x3 cell placement of a 30x30 image whose top row has scrolled out.
    let p = KittyPlacement {
        cols: 3,
        rows: 3,
        pixel_width: 30,
        pixel_height: 30,
        source_width: 30,
        source_height: 30,
        ..placement(0, -1)
    };
    let mut w = wanted("p1", 1, p);
    w.cell = (10, 10);
    w.image.width = 30;
    w.image.height = 30;
    let out = text(host.encode(&[w], &mut load));
    // Two rows show, from pixel row 10 down, drawn at the pane's top row.
    assert!(
        out.ends_with("\x1b[6;11H\x1b_Ga=p,i=10000,p=1,c=3,r=2,z=0,C=1,q=2,y=10,h=20;\x1b\\"),
        "{out:?}"
    );
}

#[test]
fn placements_outside_the_pane_draw_nothing() {
    let mut host = HostGraphics::default();
    let beside = wanted("p1", 1, placement(20, 0));
    let below = wanted("p1", 1, placement(0, 10));
    assert!(host.encode(&[beside, below], &mut load).is_empty());

    let mut empty = wanted("p1", 1, placement(0, 0));
    empty.area.height = 0;
    assert!(host.encode(&[empty], &mut load).is_empty());
}

#[test]
fn a_cleared_host_screen_frees_its_images_and_gets_everything_again() {
    let mut host = HostGraphics::default();
    let frame = [wanted("p1", 1, placement(2, 1))];
    host.encode(&frame, &mut load);
    let freed = text(host.release_all());
    assert_eq!(freed, "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\");
    let out = text(host.encode(&frame, &mut load));
    assert!(out.contains("i=10001,q=2,m=0"), "{out:?}");
    assert!(out.contains("a=p,i=10001"), "{out:?}");
    assert!(!out.contains("a=d"), "{out:?}");
    assert!(HostGraphics::default().release_all().is_empty());
}

#[test]
fn pixels_that_are_not_ready_are_retried_on_the_next_frame() {
    let mut host = HostGraphics::default();
    let frame = [wanted("p1", 1, placement(2, 1))];
    assert!(host.encode(&frame, &mut |_: &Wanted| None).is_empty());
    assert!(!host.encode(&frame, &mut load).is_empty());
}

#[test]
fn overlapping_equal_z_sources_keep_distinct_host_ids() {
    let mut host = HostGraphics::default();
    let out = text(host.encode(
        &[
            wanted("p1", 1, placement(0, 0)),
            wanted("p2", 1, placement(0, 0)),
        ],
        &mut load,
    ));
    assert!(out.contains("i=10000,q=2,m=0"), "{out:?}");
    assert!(out.contains("i=10001,q=2,m=0"), "{out:?}");
    // Closing p1 deletes p1's placement and leaves p2 untouched (10000 retained in LRU).
    let out = text(host.encode(&[wanted("p2", 1, placement(0, 0))], &mut load));
    assert_eq!(out, "\x1b_Ga=d,d=i,i=10000,p=1,q=2;\x1b\\");
}

#[test]
fn graphics_answers_are_cut_out_of_a_mixed_reply() {
    let mixed = b"\x1b[?62;22c\x1b_Gi=31;OK\x1b\\\x1b[0n\x1b_Gi=32;EINVAL\x1b\\";
    assert_eq!(
        super::without_graphics_answers(mixed),
        b"\x1b[?62;22c\x1b[0n"
    );
    assert_eq!(super::without_graphics_answers(b"abc"), b"abc");
    assert_eq!(
        super::without_graphics_answers(b"a\x1b_Gi=1;OK"),
        b"a\x1b_Gi=1;OK"
    );
}

#[test]
fn anonymous_and_explicit_placements_of_one_image_all_reach_the_host() {
    let mut vt = hc_vt::Vt::new(80, 24, 0);
    vt.enable_kitty_graphics().unwrap();
    vt.feed(b"\x1b_Ga=T,f=32,s=2,v=2,i=7,c=4,r=2,q=2;/wAA/wD/AP8AAP///////w==\x1b\\");
    vt.feed(b"\x1b[5;1H\x1b_Ga=p,i=7,c=4,r=2,q=2\x1b\\");
    vt.feed(b"\x1b[9;1H\x1b_Ga=p,i=7,p=1,c=4,r=2,q=2\x1b\\");
    let mut frame = Vec::new();
    super::collect(&mut frame, "p1", AREA, &vt);
    assert_eq!(frame.len(), 3);
    assert!(
        frame.iter().any(|w| w.duplicate > 0),
        "the VT must report a colliding id for this test to mean anything"
    );
    let ids: std::collections::HashSet<_> = frame
        .iter()
        .map(|w| (w.placement.placement_id, w.duplicate))
        .collect();
    assert_eq!(ids.len(), 3, "each placement needs its own key: {ids:?}");

    let mut host = HostGraphics::default();
    let mut load_from_vt = |w: &Wanted| vt.kitty_image(w.image.id);
    let out = text(host.encode(&frame, &mut load_from_vt));
    assert_eq!(out.matches("a=p,").count(), 3, "{out:?}");
    assert!(host.encode(&frame, &mut load_from_vt).is_empty());
}
