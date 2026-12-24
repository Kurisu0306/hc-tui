//! An agent's reported status message as one line of plain text.
//!
//! The message is program output, so it is sanitized in one forward pass
//! over a bounded prefix: every step consumes input and nothing is scanned
//! twice, so cost is linear and capped at [`MAX_SCAN_BYTES`] however many
//! escape introducers the program sends.

use super::text::csi_tail;
use unicode_width::UnicodeWidthChar;

/// How much of a message is read. A status message is a headline; the row
/// truncates it to the sidebar width long before this. Longer messages are
/// cut here, and the cut never splits a character.
pub(crate) const MAX_SCAN_BYTES: usize = 4096;

/// An agent's reported status message as one line of plain text for a
/// sidebar row, or `None` when nothing visible is left.
///
/// Only the first line with a visible character is kept. The message is a
/// headline; later lines are detail (a stack trace, a pasted block) that
/// must not spread over a row, and joining them would let any line the
/// program sends pass as part of the headline. Within that line:
/// - complete CSI sequences (`ESC [` or C1 `U+009B`, to a final byte) are
///   dropped whole, and so are OSC sequences (`ESC ]` or C1 `U+009D`, to
///   BEL, `ESC \` or C1 ST `U+009C`);
/// - an OSC that never ends hides the rest of its line, as a terminal
///   would; an incomplete CSI keeps its text;
/// - every other control (C0, ESC, DEL, C1) is dropped, tab flattens to a
///   space, and so are invisible format characters (zero-width and
///   bidirectional overrides);
/// - a line with no visible base character (only spaces or combining marks)
///   is empty. Combining marks on visible letters stay.
///
/// The result is trimmed. Only the first [`MAX_SCAN_BYTES`] are read.
pub fn clean_status_message(text: &str) -> Option<String> {
    sanitize(text, MAX_SCAN_BYTES)
}

/// [`clean_status_message`] with the read bound as a parameter.
pub(super) fn sanitize(text: &str, max_bytes: usize) -> Option<String> {
    let mut rest = prefix(text, max_bytes);
    let mut line = String::new();
    let mut visible = false;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            c if is_line_break(c) => {
                if visible {
                    break;
                }
                line.clear();
            }
            '\x1b' => match rest.chars().next() {
                Some('[') => {
                    if let Some(tail) = csi_tail(&rest[1..]) {
                        rest = tail;
                    }
                }
                Some(']') => rest = osc_tail(&rest[1..]),
                _ => {}
            },
            '\u{9b}' => {
                if let Some(tail) = csi_tail(rest) {
                    rest = tail;
                }
            }
            '\u{9d}' => rest = osc_tail(rest),
            '\t' => line.push(' '),
            c if c.is_control() || is_invisible_format(c) => {}
            c => {
                visible |= !c.is_whitespace() && c.width().is_some_and(|w| w > 0);
                line.push(c);
            }
        }
    }
    let line = line.trim();
    (visible && !line.is_empty()).then(|| line.to_owned())
}

/// The first `max` bytes of `text`, cut back to a character boundary.
fn prefix(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The text after an OSC payload. A terminator (BEL, `ESC \`, C1 ST) is
/// consumed; a line break or the end of the input is not, so an OSC that
/// never ends hides the rest of its line and no more.
fn osc_tail(s: &str) -> &str {
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '\x07' | '\u{9c}' => return &s[i + c.len_utf8()..],
            '\x1b' if matches!(chars.peek(), Some(&(_, '\\'))) => return &s[i + 2..],
            c if is_line_break(c) => return &s[i..],
            _ => {}
        }
    }
    ""
}

/// What ends a line: LF, CR, VT, FF, NEL, LS and PS.
fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// Zero-width and bidirectional format characters: they print nothing but
/// change how the rest of the line reads.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'
            | '\u{2066}'..='\u{2069}' | '\u{feff}'
    )
}

#[cfg(test)]
#[path = "status_message_tests.rs"]
mod tests;
