//! Regression tests for single-line relay reconnect notices (#356).

use hc_vt::Vt;

fn row_text(row: &hc_vt::Row) -> String {
    row.cells.iter().map(|c| c.text.as_str()).collect()
}

/// CAN (`\x18`) aborts an interrupted escape/APC sequence, and
/// `\r\x1b[0m\x1b[2K[line lost]` overwrites the active row in place without
/// adding scrollback rows or mutating autowrap state.
#[test]
fn reconnect_notice_aborts_incomplete_sequence_and_overwrites_in_place() {
    let mut t = Vt::new(48, 3, 1 << 20);
    t.feed(b"older\r\ntop-row\r\nsecond-row\r\nbottom-row");

    let before_total = t.total_rows().unwrap();
    let before_bar = t.scrollbar().unwrap();
    let before_frame = t.frame(16).unwrap();
    let before_history: Vec<String> = before_frame
        .rows
        .iter()
        .filter(|r| r.y < 0)
        .map(row_text)
        .collect();
    assert_eq!(before_total, 4);
    assert_eq!(before_history.len(), 1);
    assert!(before_history[0].starts_with("older"));

    // Simulate a dropped link mid-APC sequence followed by #356's single-line notice.
    t.feed(b"\x1b_Gm=1;AAAA");
    t.feed(b"\x18\r\x1b[0m\x1b[2K[line lost]");

    assert_eq!(t.total_rows().unwrap(), before_total);
    assert_eq!(t.scrollbar().unwrap().total, before_bar.total);
    assert!(t.mode(7).unwrap(), "autowrap mode must stay enabled");

    let after_frame = t.frame(16).unwrap();
    let after_history: Vec<String> = after_frame
        .rows
        .iter()
        .filter(|r| r.y < 0)
        .map(row_text)
        .collect();
    assert_eq!(after_history, before_history);

    let viewport: Vec<String> = after_frame
        .rows
        .iter()
        .filter(|r| r.y >= 0)
        .map(row_text)
        .collect();
    assert!(viewport[0].starts_with("top-row"));
    assert!(viewport[1].starts_with("second-row"));
    assert_eq!(viewport[2].trim_end(), "[line lost]");

    // Subsequent repaint overwrites the notice cleanly without lingering escapes.
    t.feed(b"\r\x1b[2Kbottom-row");
    let restored = t.frame(16).unwrap();
    assert_eq!(t.total_rows().unwrap(), before_total);
    let restored_bottom = restored
        .rows
        .iter()
        .find(|r| r.y == 2)
        .map(row_text)
        .unwrap();
    assert_eq!(restored_bottom.trim_end(), "bottom-row");
}

/// Exact-width `[line lost]` (11 cols) preserves DECAWM (mode 7) whether
/// autowrap was enabled or disabled, and does not create extra scrollback.
#[test]
fn reconnect_notice_preserves_autowrap_at_exact_width() {
    for wrap in [true, false] {
        let mut t = Vt::new(11, 2, 1 << 20);
        t.feed(if wrap { b"\x1b[?7h" } else { b"\x1b[?7l" });
        assert_eq!(t.mode(7).unwrap(), wrap);

        t.feed(b"x\r\ny");
        t.feed(b"\x18\r\x1b[0m\x1b[2K[line lost]");

        assert_eq!(t.mode(7).unwrap(), wrap);
        assert_eq!(t.total_rows().unwrap(), 2);
        let f = t.frame(0).unwrap();
        assert_eq!(row_text(&f.rows[0]).trim_end(), "x");
        assert_eq!(row_text(&f.rows[1]).trim_end(), "[line lost]");
    }
}
