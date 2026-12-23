//! Where a search query's words are in a drawn text.

use ratatui::{buffer::Buffer, layout::Rect, style::Style};
use unicode_width::UnicodeWidthChar;

/// The columns of `text` that the words of `query` cover, as `start..end`. Case is ignored, as
/// the search itself ignores it.
fn matched_columns(text: &str, query: &str) -> Vec<std::ops::Range<u16>> {
    // Lowercasing can change how many bytes a character takes, so each lowered byte remembers
    // the columns of the character it came from.
    let mut lowered = String::new();
    let mut columns = Vec::new();
    let mut column = 0;
    for ch in text.chars() {
        let end = column + ch.width().unwrap_or(0) as u16;
        lowered.extend(ch.to_lowercase());
        columns.resize(lowered.len(), column..end);
        column = end;
    }
    query
        .to_lowercase()
        .split_whitespace()
        .flat_map(|word| {
            lowered
                .match_indices(word)
                .map(|(at, word)| columns[at].start..columns[at + word.len() - 1].end)
        })
        .collect()
}

/// Lays `style` over what `query` matched in `text`, which is drawn at `x`, `y` and cut off at
/// `right`.
pub(crate) fn mark(
    buffer: &mut Buffer,
    (x, y, right): (u16, u16, u16),
    text: &str,
    query: &str,
    style: Style,
) {
    for columns in matched_columns(text, query) {
        let start = x.saturating_add(columns.start).min(right);
        let end = x.saturating_add(columns.end).min(right);
        buffer.set_style(Rect::new(start, y, end - start, 1), style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_found_wherever_it_is_whatever_its_case() {
        assert_eq!(matched_columns("Fix the fixture", "FIX"), [0..3, 8..11]);
        assert_eq!(matched_columns("fix the picker", "pick fix"), [8..12, 0..3]);
        assert_eq!(matched_columns("修复 Picker", "pick 复"), [5..9, 2..4]);
        // `İ` lowercases to two characters; the columns stay those of the text.
        assert_eq!(matched_columns("İ x y", "x y"), [2..3, 4..5]);
        assert!(matched_columns("fix", "  ").is_empty());
        assert!(matched_columns("fix", "picker").is_empty());
    }
}
