// Derived in part from herdr src/app/actions.rs (`safe_web_url`,
// `url_span_at_column`) and src/platform/linux.rs (`open_url`) (Apache-2.0).
//! Pane hyperlinks: sanitized screen-space OSC 8 map for host rendering
//! and safe `http(s)` URL resolution / opening for `Ctrl+Click`.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::sync::Arc;

use hc_vt::ViewportHyperlink;
use ratatui::layout::Rect;

/// Injectable URL opener hook for `Ctrl+Click` link activation.
pub(crate) type UrlOpener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Maximum byte length of an OSC 8 URI forwarded to the host terminal or
/// opened in the system browser.
const MAX_URI_BYTES: usize = 2048;

/// Sanitizes an OSC 8 URI before writing it inside `\x1b]8;;<uri>\x1b\\`.
/// Rejects empty URIs, overly long URIs, and any control character (C0,
/// DEL, or C1) so a pane program can never break out of OSC 8 into host
/// escape sequences.
pub(crate) fn sanitize_osc8_uri(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_URI_BYTES {
        return None;
    }
    if raw.chars().any(char::is_control) {
        return None;
    }
    Some(raw.to_owned())
}

/// Validates a URL for automatic launch via `xdg-open` / `open`.
/// Only `http://` and `https://` URLs with a non-empty host and no
/// whitespace or control characters are accepted.
pub(crate) fn safe_web_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_URI_BYTES {
        return None;
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return None;
    }
    let after_scheme = strip_ascii_prefix(trimmed, "https://")
        .or_else(|| strip_ascii_prefix(trimmed, "http://"))?;
    let host_part = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    if host_part.is_empty() || host_part.starts_with('-') {
        return None;
    }
    Some(trimmed.to_owned())
}

fn strip_ascii_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Finds a plain-text `http://` or `https://` URL covering `byte_idx` on
/// a logical terminal line, trimming trailing sentence punctuation and
/// unmatched closing brackets.
pub(crate) fn url_at_byte(line: &str, byte_idx: usize) -> Option<String> {
    if byte_idx >= line.len() {
        return None;
    }
    let mut search_from = 0usize;
    while search_from < line.len() {
        let Some(rel) = find_scheme_start(&line[search_from..]) else {
            break;
        };
        let start = search_from + rel;
        let end = scan_url_end(line, start);
        if byte_idx >= start && byte_idx < end {
            return safe_web_url(&line[start..end]);
        }
        search_from = end.max(start + 1);
    }
    None
}

fn find_scheme_start(haystack: &str) -> Option<usize> {
    let bytes = haystack.as_bytes();
    for (idx, _) in haystack.char_indices() {
        let rest = &bytes[idx..];
        if (rest.len() >= 8 && rest[..8].eq_ignore_ascii_case(b"https://"))
            || (rest.len() >= 7 && rest[..7].eq_ignore_ascii_case(b"http://"))
        {
            return Some(idx);
        }
    }
    None
}

fn scan_url_end(line: &str, start: usize) -> usize {
    let mut end = start;
    for (offset, ch) in line[start..].char_indices() {
        if ch.is_whitespace()
            || ch.is_control()
            || matches!(ch, '<' | '>' | '"' | '\'' | '`' | '\\')
        {
            break;
        }
        end = start + offset + ch.len_utf8();
    }
    trim_trailing_url_punctuation(&line[start..end]) + start
}

fn trim_trailing_url_punctuation(candidate: &str) -> usize {
    let mut trimmed = candidate;
    while let Some(last) = trimmed.chars().next_back() {
        let drop = match last {
            '.' | ',' | ';' | ':' | '!' | '?' => true,
            ')' => unmatched_closer(trimmed, '(', ')'),
            ']' => unmatched_closer(trimmed, '[', ']'),
            '}' => unmatched_closer(trimmed, '{', '}'),
            _ => false,
        };
        if !drop {
            break;
        }
        trimmed = &trimmed[..trimmed.len() - last.len_utf8()];
    }
    trimmed.len()
}

fn unmatched_closer(text: &str, open: char, close: char) -> bool {
    let opens = text.chars().filter(|&c| c == open).count();
    let closes = text.chars().filter(|&c| c == close).count();
    closes > opens
}

/// Opens a validated `http(s)` URL in the client host's default browser
/// without blocking the TUI event loop or leaking stdio into the screen.
pub(crate) fn open_url(raw: &str) -> Result<(), String> {
    let url = safe_web_url(raw).ok_or_else(|| "unsupported link URL".to_owned())?;
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(target_os = "macos"))]
    let program = "xdg-open";

    let mut child = Command::new(program)
        .arg(&url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("{program}: {err}"))?;
    // Reap the launcher child off-thread so repeated clicks never leave
    // zombie processes behind.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Screen-space OSC 8 hyperlink table for one composed frame.
///
/// Cells are stored in `(row, col)` order so raster iteration and
/// frame-to-frame diffing stay deterministic and fast; frames with no
/// hyperlinks allocate nothing.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ScreenHyperlinks {
    uris: Vec<String>,
    /// `(y, x) -> index into uris`.
    cells: BTreeMap<(u16, u16), u32>,
}

impl ScreenHyperlinks {
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn clear(&mut self) {
        self.uris.clear();
        self.cells.clear();
    }

    pub fn insert_span(&mut self, rect: Rect, span: &ViewportHyperlink) {
        if span.row >= rect.height || span.start_col >= rect.width {
            return;
        }
        let Some(uri) = sanitize_osc8_uri(&span.uri) else {
            return;
        };
        let end_col = span.end_col.min(rect.width);
        if span.start_col >= end_col {
            return;
        }
        let idx = self.intern(uri);
        let y = rect.y.saturating_add(span.row);
        for col in span.start_col..end_col {
            let x = rect.x.saturating_add(col);
            self.cells.insert((y, x), idx);
        }
    }

    pub fn remove_cell(&mut self, x: u16, y: u16) {
        self.cells.remove(&(y, x));
    }

    pub fn clear_rect(&mut self, rect: Rect) {
        if self.cells.is_empty() || rect.is_empty() {
            return;
        }
        let x_end = rect.x.saturating_add(rect.width);
        let y_end = rect.y.saturating_add(rect.height);
        self.cells
            .retain(|&(y, x), _| !(y >= rect.y && y < y_end && x >= rect.x && x < x_end));
    }

    pub fn uri_at(&self, x: u16, y: u16) -> Option<&str> {
        let &idx = self.cells.get(&(y, x))?;
        self.uris.get(idx as usize).map(String::as_str)
    }

    /// Yields every `(x, y)` currently carrying a hyperlink, in row-major order.
    pub fn coords(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.cells.keys().map(|&(y, x)| (x, y))
    }

    /// Yields every `(x, y)` whose hyperlink URI differs between `prev`
    /// and `self`, in row-major `(y, x)` order.
    pub fn changed_coords<'a>(&'a self, prev: &'a ScreenHyperlinks) -> Vec<(u16, u16)> {
        if self.is_empty() && prev.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut left = self.cells.iter().peekable();
        let mut right = prev.cells.iter().peekable();
        while let (Some(&(&lk, &li)), Some(&(&rk, &ri))) = (left.peek(), right.peek()) {
            match lk.cmp(&rk) {
                std::cmp::Ordering::Less => {
                    out.push((lk.1, lk.0));
                    left.next();
                }
                std::cmp::Ordering::Greater => {
                    out.push((rk.1, rk.0));
                    right.next();
                }
                std::cmp::Ordering::Equal => {
                    if self.uris.get(li as usize) != prev.uris.get(ri as usize) {
                        out.push((lk.1, lk.0));
                    }
                    left.next();
                    right.next();
                }
            }
        }
        for (&(y, x), _) in left {
            out.push((x, y));
        }
        for (&(y, x), _) in right {
            out.push((x, y));
        }
        out
    }

    fn intern(&mut self, uri: String) -> u32 {
        if let Some(pos) = self.uris.iter().position(|existing| existing == &uri) {
            return pos as u32;
        }
        let idx = self.uris.len() as u32;
        self.uris.push(uri);
        idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_osc8_rejects_control_characters_and_oversized_uris() {
        assert_eq!(
            sanitize_osc8_uri("https://example.com/a?b=1&c=2"),
            Some("https://example.com/a?b=1&c=2".into())
        );
        assert_eq!(sanitize_osc8_uri(""), None);
        assert_eq!(sanitize_osc8_uri("https://a\x1b\\injected"), None);
        assert_eq!(sanitize_osc8_uri("https://a\x07bel"), None);
        assert_eq!(sanitize_osc8_uri("https://a\nnewline"), None);
        assert_eq!(sanitize_osc8_uri("https://a\u{009c}st"), None);
        let huge = format!("https://example.com/{}", "x".repeat(MAX_URI_BYTES));
        assert_eq!(sanitize_osc8_uri(&huge), None);
    }

    #[test]
    fn safe_web_url_only_allows_http_and_https_with_a_host() {
        assert_eq!(
            safe_web_url("https://example.com:8443/path?x=1"),
            Some("https://example.com:8443/path?x=1".into())
        );
        assert_eq!(
            safe_web_url("HTTP://100.64.0.1:8080/preview"),
            Some("HTTP://100.64.0.1:8080/preview".into())
        );
        assert_eq!(safe_web_url("file:///etc/passwd"), None);
        assert_eq!(safe_web_url("javascript:alert(1)"), None);
        assert_eq!(safe_web_url("https://"), None);
        assert_eq!(safe_web_url("https:///only-path"), None);
        assert_eq!(safe_web_url("https://-flag.example"), None);
        assert_eq!(safe_web_url("https://example.com/has space"), None);
    }

    #[test]
    fn url_at_byte_handles_punctuation_balanced_parens_and_misses() {
        let line = "see (https://en.wikipedia.org/wiki/Rust_(programming_language)).";
        let start = line.find("https://").unwrap();
        assert_eq!(
            url_at_byte(line, start + 10).as_deref(),
            Some("https://en.wikipedia.org/wiki/Rust_(programming_language)")
        );
        assert_eq!(url_at_byte(line, 0), None);
        assert_eq!(url_at_byte(line, line.len() - 1), None);
    }

    #[test]
    fn screen_hyperlinks_diff_detects_added_removed_and_changed_uris() {
        let rect = Rect::new(2, 1, 10, 2);
        let mut prev = ScreenHyperlinks::default();
        prev.insert_span(
            rect,
            &ViewportHyperlink {
                row: 0,
                start_col: 0,
                end_col: 3,
                uri: "https://one.example".into(),
            },
        );
        let mut next = ScreenHyperlinks::default();
        next.insert_span(
            rect,
            &ViewportHyperlink {
                row: 0,
                start_col: 1,
                end_col: 4,
                uri: "https://two.example".into(),
            },
        );
        // (2,1) removed, (3,1) & (4,1) URI changed, (5,1) added.
        assert_eq!(
            next.changed_coords(&prev),
            vec![(2, 1), (3, 1), (4, 1), (5, 1)]
        );
    }
}
