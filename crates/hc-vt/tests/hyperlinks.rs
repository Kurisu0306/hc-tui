//! OSC 8 hyperlink queries and logical-line reconstruction over `Vt`.

use hc_vt::{ViewportHyperlink, Vt};

#[test]
fn osc8_hyperlink_spans_and_point_queries_cover_ascii_and_wide_text() {
    let mut vt = Vt::new(40, 4, 1024);
    vt.feed(b"go \x1b]8;;https://example.com/guide\x1b\\\xe7\x82\xb9\xe5\x87\xbb\x1b]8;;\x1b\\ ok");

    // "go " occupies cols 0..3, "点击" occupies cols 3..7 (two 2-cell CJK glyphs).
    let spans = vt.viewport_hyperlinks(40, 4).unwrap();
    assert_eq!(
        spans,
        vec![ViewportHyperlink {
            row: 0,
            start_col: 3,
            end_col: 7,
            uri: "https://example.com/guide".into(),
        }]
    );

    assert_eq!(vt.hyperlink_at_viewport(2, 0), None);
    // Both leading and trailing cells of each CJK character resolve to the URI.
    for col in 3..7 {
        assert_eq!(
            vt.hyperlink_at_viewport(col, 0).as_deref(),
            Some("https://example.com/guide"),
            "col {col}"
        );
    }
    assert_eq!(vt.hyperlink_at_viewport(7, 0), None);
}

#[test]
fn viewport_hyperlinks_follow_scrollback_and_alt_screen() {
    let mut vt = Vt::new(30, 3, 1024);
    vt.feed(b"\x1b]8;;https://top.example\x1b\\top\x1b]8;;\x1b\\\r\n2\r\n3\r\n4");

    // Top line scrolled off viewport.
    assert!(vt.viewport_hyperlinks(30, 3).unwrap().is_empty());

    // Scrolling up one line brings the link back to viewport row 0.
    vt.scroll_delta(-1);
    let spans = vt.viewport_hyperlinks(30, 3).unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].row, 0);
    assert_eq!(spans[0].uri, "https://top.example");
    assert_eq!(
        vt.hyperlink_at_viewport(1, 0).as_deref(),
        Some("https://top.example")
    );

    // Alternate screen has independent hyperlinks.
    vt.scroll_to_bottom();
    vt.feed(b"\x1b[?1049h\x1b[H\x1b]8;;https://alt.example\x1b\\alt\x1b]8;;\x1b\\");
    assert_eq!(
        vt.hyperlink_at_viewport(0, 0).as_deref(),
        Some("https://alt.example")
    );
    vt.feed(b"\x1b[?1049l");
    assert_eq!(vt.hyperlink_at_viewport(0, 0), None);
}

#[test]
fn logical_line_joins_soft_wrapped_url_and_maps_clicked_byte() {
    let mut vt = Vt::new(16, 4, 1024);
    vt.feed(b"see https://example.com/very/long/path here");

    // Row 0 (16 cols): "see https://exam"
    // Row 1 (16 cols): "ple.com/very/lon" -> col 2 is 'e' (byte 18).
    let (line, byte) = vt.viewport_logical_line_at(2, 1).unwrap().unwrap();
    assert!(
        line.contains("https://example.com/very/long/path"),
        "{line:?}"
    );
    assert_eq!(&line[byte..byte + 1], "e");
}

#[test]
fn long_hyperlink_uri_exceeding_stack_buffer_reads_cleanly() {
    let mut vt = Vt::new(40, 2, 0);
    let uri = format!("https://example.com/{}", "a".repeat(400));
    vt.feed(format!("\x1b]8;;{uri}\x1b\\link\x1b]8;;\x1b\\").as_bytes());
    assert_eq!(
        vt.hyperlink_at_viewport(0, 0).as_deref(),
        Some(uri.as_str())
    );
}
