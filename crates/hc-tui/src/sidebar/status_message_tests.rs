use super::*;
use std::time::{Duration, Instant};

fn msg(text: &str) -> Option<String> {
    clean_status_message(text)
}

#[test]
fn c1_sequences_drop_whole_like_their_seven_bit_forms() {
    // C1 CSI: parameters and final byte go with the introducer.
    assert_eq!(msg("\u{9b}31mFix\u{9b}0m").as_deref(), Some("Fix"));
    assert_eq!(msg("\u{9b}2J\u{9b}Hwiped").as_deref(), Some("wiped"));
    // C1 OSC ends at C1 ST, BEL or ESC \.
    assert_eq!(msg("\u{9d}0;hidden\u{9c}ok").as_deref(), Some("ok"));
    assert_eq!(msg("\u{9d}0;hidden\x07ok").as_deref(), Some("ok"));
    assert_eq!(msg("\u{9d}0;hidden\x1b\\ok").as_deref(), Some("ok"));
    // 7-bit OSC may end at C1 ST too.
    assert_eq!(msg("\x1b]0;hidden\u{9c}ok").as_deref(), Some("ok"));
    // A lone C1 ST is just a dropped control.
    assert_eq!(msg("a\u{9c}b").as_deref(), Some("ab"));
}

#[test]
fn an_unterminated_osc_hides_the_rest_of_its_line_only() {
    assert_eq!(msg("ok\x1b]0;never ends").as_deref(), Some("ok"));
    assert_eq!(msg("ok\u{9d}0;never ends").as_deref(), Some("ok"));
    // A line break ends it: the next line is still a candidate.
    assert_eq!(msg("\x1b]0;hidden\nreal").as_deref(), Some("real"));
    assert_eq!(msg("\x1b]0;hid\nden\x07real").as_deref(), Some("denreal"));
}

#[test]
fn a_truncated_csi_keeps_its_text_like_clean_ansi() {
    assert_eq!(msg("trunc\x1b[1;3").as_deref(), Some("trunc[1;3"));
    assert_eq!(msg("trunc\u{9b}1;3").as_deref(), Some("trunc1;3"));
}

#[test]
fn a_line_without_a_visible_base_character_is_empty() {
    for blank in [
        "\u{0301}",
        "\u{0301}\u{0302}",
        " \u{0301} ",
        "\u{200d}\u{fe0f}",
        "\x1b[0m\u{0301}",
    ] {
        assert_eq!(msg(blank), None, "{blank:?}");
    }
    // The next line shows instead.
    assert_eq!(msg("\u{0301}\nreal").as_deref(), Some("real"));
    // Accents on visible letters stay, precomposed or not.
    assert_eq!(
        msg("cafe\u{0301} ready").as_deref(),
        Some("cafe\u{0301} ready")
    );
    assert_eq!(msg("Zürich").as_deref(), Some("Zürich"));
}

#[test]
fn work_is_linear_in_the_input() {
    // Repeated unterminated introducers used to rescan to the end each time.
    for unit in ["\x1b]", "\u{9d}", "\x1b[", "\x1b]0;", "\x1b[1;"] {
        let text = unit.repeat(1_000_000 / unit.len());
        let start = Instant::now();
        let _ = sanitize(&text, usize::MAX);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "{unit:?} took {:?}",
            start.elapsed()
        );
    }
    // And through the public entry point, with its default bound.
    let start = Instant::now();
    assert_eq!(msg(&"\x1b]".repeat(100_000)), None);
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn only_the_start_of_a_long_message_is_scanned() {
    let long = "a".repeat(100_000);
    let out = msg(&long).unwrap();
    assert_eq!(out.len(), MAX_SCAN_BYTES);
    // The cut never splits a character.
    let wide = "日".repeat(10_000);
    let out = msg(&wide).unwrap();
    assert!(out.len() <= MAX_SCAN_BYTES && out.chars().all(|c| c == '日'));
    // Scanning stops at the first visible line, whatever follows.
    let tail = format!("first\n{}", "\x1b]".repeat(100_000));
    assert_eq!(msg(&tail).as_deref(), Some("first"));
}
