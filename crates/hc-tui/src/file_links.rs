// Derived in part from herdr-app src/links.rs (Apache-2.0).
//! File-link resolution (`file://` OSC 8 URIs and plain-text file paths with
//! optional line/range/column suffixes).

#[path = "file_links_path.rs"]
mod path_ops;

use path_ops::looks_like_file_path;
pub(crate) use path_ops::{
    ExternalOpener, display_path_with_home, expand_opener_argv, is_audio_path, is_html_path,
    is_image_path, opener_supports_remote, resolve_path, spawn_external_opener,
};

use crate::hyperlinks::{safe_web_url, url_at_byte};

/// Maximum length of a candidate file URI or path token.
const MAX_PATH_BYTES: usize = 2048;

/// Resolved target under a clicked or hovered pane cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedLink {
    Web(String),
    File(FileLink),
}

/// Parsed file reference extracted from an OSC 8 `file://` URI or plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileLink {
    /// Original matched URI or plain-text token for display/hints.
    pub raw: String,
    /// Decoded path (absolute, `~/...`, `$HOME/...`, `$PWD/...`, or relative).
    pub path: String,
    /// Optional 1-based start line.
    pub line: Option<u32>,
    /// Optional 1-based inclusive end line (`>= line` when present).
    pub end_line: Option<u32>,
    /// Optional 1-based column.
    pub column: Option<u32>,
}

impl FileLink {
    /// Formats `:line`, `:start-end`, or `:line:col` for display and copy.
    pub(crate) fn location_suffix(&self) -> String {
        match (self.line, self.end_line, self.column) {
            (Some(start), Some(end), _) if end > start => format!(":{start}-{end}"),
            (Some(line), _, Some(col)) => format!(":{line}:{col}"),
            (Some(line), _, None) => format!(":{line}"),
            (None, _, _) => String::new(),
        }
    }

    /// Formats `Lstart-end` / `Lline` / `Lline:col` for compact modal headers.
    pub(crate) fn header_location(&self) -> String {
        match (self.line, self.end_line, self.column) {
            (Some(start), Some(end), _) if end > start => format!("L{start}-{end}"),
            (Some(line), _, Some(col)) => format!("L{line}:{col}"),
            (Some(line), _, None) => format!("L{line}"),
            (None, _, _) => String::new(),
        }
    }
}

/// Resolves a web URL or file link under viewport `(col, row)` of `vt`:
/// 1. An OSC 8 hyperlink attached to that cell (`http(s)://` or `file://`; an
///    explicit OSC 8 link with another scheme does not fall back to plain text).
/// 2. Otherwise, a plain-text `http(s)://` URL covering `(col, row)` on the
///    soft-wrapped logical line.
/// 3. Otherwise, a plain-text file path covering `(col, row)` on that line.
pub(crate) fn resolve_pane_link(vt: &hc_vt::Vt, col: u16, row: u16) -> Option<ResolvedLink> {
    if let Some(uri) = vt.hyperlink_at_viewport(col, row) {
        if let Some(web) = safe_web_url(&uri) {
            return Some(ResolvedLink::Web(web));
        }
        let mut file = parse_file_uri(&uri)?;
        if file.line.is_none()
            && let Ok(Some((line, byte_idx))) = vt.viewport_logical_line_at(col, row)
            && let Some((l, end_l, col_n)) = visible_location_at_byte(&line, byte_idx)
        {
            file.line = l;
            file.end_line = end_l;
            file.column = col_n;
        }
        return Some(ResolvedLink::File(file));
    }
    let (line, byte_idx) = vt.viewport_logical_line_at(col, row).ok()??;
    if let Some(web) = url_at_byte(&line, byte_idx) {
        return Some(ResolvedLink::Web(web));
    }
    file_link_at_byte(&line, byte_idx).map(ResolvedLink::File)
}

fn visible_location_at_byte(line: &str, byte_idx: usize) -> Option<ParsedLoc> {
    let (start, end) = token_bounds_at(line, byte_idx)?;
    let (start, end) = trim_token_wrappers(line, start, end);
    if byte_idx < start || byte_idx >= end {
        return None;
    }
    let token = &line[start..end];
    if let Some(frag) = token.strip_prefix('#') {
        return parse_fragment_location(frag);
    }
    parse_plain_file_token(token)
        .filter(|parsed| parsed.line.is_some())
        .map(|parsed| (parsed.line, parsed.end_line, parsed.column))
}

/// Parses an RFC 8089 `file://` URI (empty authority or `localhost` only), or a
/// single-slash `file:/abs/path` / `sandbox:/abs/path` URI. Rejects remote
/// authorities (`file://otherhost/...`), control bytes, NULs, and invalid
/// percent-encoding. Extracts `#Lstart[-Lend]` fragments and trailing
/// `:line[:col]` / `:start-end` suffixes.
pub(crate) fn parse_file_uri(raw: &str) -> Option<FileLink> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PATH_BYTES {
        return None;
    }
    if trimmed.chars().any(char::is_control) {
        return None;
    }
    let (without_fragment, fragment) = match trimmed.split_once('#') {
        Some((before, frag)) => (before, Some(frag)),
        None => (trimmed, None),
    };
    let (without_query, _query) = match without_fragment.split_once('?') {
        Some((before, query)) => (before, Some(query)),
        None => (without_fragment, None),
    };
    let path_raw = if let Some(after_scheme) = strip_ascii_prefix(without_query, "file://") {
        if let Some(rest) = after_scheme.strip_prefix('/') {
            format!("/{rest}")
        } else if let Some((authority, rest)) = after_scheme.split_once('/') {
            if !authority.eq_ignore_ascii_case("localhost") {
                return None;
            }
            format!("/{rest}")
        } else {
            return None;
        }
    } else {
        let rest = strip_ascii_prefix(without_query, "file:/")
            .or_else(|| strip_ascii_prefix(without_query, "sandbox:/"))?;
        format!("/{}", rest.trim_start_matches('/'))
    };
    let decoded = percent_decode(&path_raw)?;
    if decoded.is_empty()
        || decoded.bytes().any(|b| b == 0)
        || decoded.chars().any(char::is_control)
    {
        return None;
    }
    // Recover `/abs/path` when an upstream tool resolved `sandbox:/abs/path` against cwd.
    let decoded = match decoded.find("/sandbox:/") {
        Some(idx) => decoded[idx + "/sandbox:".len()..].to_owned(),
        None => decoded,
    };
    let frag_loc = fragment.and_then(parse_fragment_location);
    let (path, (line, end_line, column)) = if let Some(loc) = frag_loc {
        (decoded, loc)
    } else {
        split_colon_location(&decoded)
    };
    if path.is_empty() || path == "/" {
        return None;
    }
    Some(FileLink {
        raw: trimmed.to_owned(),
        path,
        line,
        end_line,
        column,
    })
}

/// Finds a plain-text file path covering `byte_idx` on a logical line.
pub(crate) fn file_link_at_byte(line: &str, byte_idx: usize) -> Option<FileLink> {
    if byte_idx >= line.len() {
        return None;
    }
    let (token_start, token_end) = token_bounds_at(line, byte_idx)?;
    let (trimmed_start, trimmed_end) = trim_token_wrappers(line, token_start, token_end);
    if byte_idx < trimmed_start || byte_idx >= trimmed_end {
        return None;
    }
    parse_plain_file_token(&line[trimmed_start..trimmed_end])
}

/// Parses a single trimmed plain-text token into a [`FileLink`].
pub(crate) fn parse_plain_file_token(token: &str) -> Option<FileLink> {
    if token.is_empty() || token.len() > MAX_PATH_BYTES {
        return None;
    }
    if token
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return None;
    }
    if token.contains("://")
        || strip_ascii_prefix(token, "file:/").is_some()
        || strip_ascii_prefix(token, "sandbox:/").is_some()
    {
        return parse_file_uri(token);
    }
    let (without_frag, frag_loc) = match token.rsplit_once('#') {
        Some((before, frag)) => match parse_fragment_location(frag) {
            Some(loc) => (before, Some(loc)),
            None => (token, None),
        },
        None => (token, None),
    };
    let (path, (line, end_line, column)) = if let Some(loc) = frag_loc {
        (without_frag.to_owned(), loc)
    } else {
        split_colon_location(without_frag)
    };
    if !looks_like_file_path(&path, line.is_some()) {
        return None;
    }
    Some(FileLink {
        raw: token.to_owned(),
        path,
        line,
        end_line,
        column,
    })
}

fn strip_ascii_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex_val(*bytes.get(i + 1)?)?;
            let lo = hex_val(*bytes.get(i + 2)?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

type ParsedLoc = (Option<u32>, Option<u32>, Option<u32>);

fn parse_fragment_location(frag: &str) -> Option<ParsedLoc> {
    let rest = frag.strip_prefix('L').or_else(|| frag.strip_prefix('l'))?;
    if let Some((start_s, end_s)) = rest.split_once('-') {
        let end_s = end_s
            .strip_prefix('L')
            .or_else(|| end_s.strip_prefix('l'))
            .unwrap_or(end_s);
        let start = parse_positive_u32(start_s)?;
        let end = parse_positive_u32(end_s)?;
        let (start, end) = if end < start {
            (end, start)
        } else {
            (start, end)
        };
        return Some((Some(start), Some(end), None));
    }
    if let Some((line_s, col_s)) = rest
        .split_once('C')
        .or_else(|| rest.split_once('c'))
        .or_else(|| rest.split_once(':'))
    {
        let line = parse_positive_u32(line_s)?;
        let col = parse_positive_u32(col_s)?;
        return Some((Some(line), None, Some(col)));
    }
    Some((Some(parse_positive_u32(rest)?), None, None))
}

fn split_colon_location(input: &str) -> (String, ParsedLoc) {
    let Some((prefix, last)) = input.rsplit_once(':') else {
        return (input.to_owned(), (None, None, None));
    };
    if prefix.is_empty() {
        return (input.to_owned(), (None, None, None));
    }
    if let Some((start_s, end_s)) = last.split_once('-')
        && let (Some(start), Some(end)) = (parse_positive_u32(start_s), parse_positive_u32(end_s))
    {
        let (start, end) = if end < start {
            (end, start)
        } else {
            (start, end)
        };
        return (prefix.to_owned(), (Some(start), Some(end), None));
    }
    if let Some(num) = parse_positive_u32(last) {
        if let Some((path_only, maybe_line)) = prefix.rsplit_once(':')
            && !path_only.is_empty()
            && let Some(line) = parse_positive_u32(maybe_line)
        {
            return (path_only.to_owned(), (Some(line), None, Some(num)));
        }
        return (prefix.to_owned(), (Some(num), None, None));
    }
    (input.to_owned(), (None, None, None))
}

fn parse_positive_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok().filter(|&n| n >= 1)
}

fn is_token_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || ch.is_control()
        || matches!(
            ch,
            '<' | '>'
                | '"'
                | '\''
                | '`'
                | ','
                | ';'
                | '\u{ff08}'
                | '\u{ff09}'
                | '\u{3010}'
                | '\u{3011}'
                | '\u{300c}'
                | '\u{300d}'
                | '\u{300e}'
                | '\u{300f}'
                | '\u{300a}'
                | '\u{300b}'
                | '\u{ff0c}'
                | '\u{3002}'
                | '\u{3001}'
                | '\u{ff1b}'
                | '\u{ff1a}'
                | '\u{ff01}'
                | '\u{ff1f}'
        )
}

fn token_bounds_at(line: &str, byte_idx: usize) -> Option<(usize, usize)> {
    let mut anchor = byte_idx;
    while anchor > 0 && !line.is_char_boundary(anchor) {
        anchor -= 1;
    }
    let ch = line[anchor..].chars().next()?;
    if is_token_delimiter(ch) {
        return None;
    }
    let mut start = anchor;
    for (idx, c) in line[..anchor].char_indices().rev() {
        if is_token_delimiter(c) {
            break;
        }
        start = idx;
    }
    let mut end = anchor + ch.len_utf8();
    for (offset, c) in line[end..].char_indices() {
        if is_token_delimiter(c) {
            break;
        }
        end = anchor + ch.len_utf8() + offset + c.len_utf8();
    }
    Some((start, end))
}

fn trim_token_wrappers(line: &str, mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end {
        let Some(first) = line[start..end].chars().next() else {
            break;
        };
        if matches!(first, '(' | '[' | '{') {
            start += first.len_utf8();
        } else {
            break;
        }
    }
    while start < end {
        let slice = &line[start..end];
        let Some(last) = slice.chars().next_back() else {
            break;
        };
        let drop = match last {
            '.' | ':' | '!' | '?' => true,
            ')' => unmatched_closer(slice, '(', ')'),
            ']' => unmatched_closer(slice, '[', ']'),
            '}' => unmatched_closer(slice, '{', '}'),
            _ => false,
        };
        if !drop {
            break;
        }
        end -= last.len_utf8();
    }
    (start, end)
}

fn unmatched_closer(text: &str, open: char, close: char) -> bool {
    let opens = text.chars().filter(|&c| c == open).count();
    let closes = text.chars().filter(|&c| c == close).count();
    closes > opens
}

#[cfg(test)]
#[path = "file_links_tests.rs"]
mod tests;
