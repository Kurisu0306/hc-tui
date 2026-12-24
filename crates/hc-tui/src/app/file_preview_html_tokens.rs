//! Low-level HTML tag scanning, attribute extraction, entity decoding, and
//! image-source parsing for the Quick Preview HTML parser.

use std::borrow::Cow;

use crate::selection::base64_decode;

/// Maximum bytes accepted for a single decoded data-URI image.
const MAX_EMBEDDED_IMAGE_BYTES: usize = 12 * 1024 * 1024;
/// Minimum base64 payload length collapsed in HTML Source display mode.
const SOURCE_COLLAPSE_MIN_B64_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ParsedImageSource {
    Embedded { format_hint: String, bytes: Vec<u8> },
    RelativePath(String),
}

pub(super) fn parse_image_src(src: &str) -> Option<ParsedImageSource> {
    if src.is_empty() {
        return None;
    }
    if let Some(rest) = strip_ascii_prefix(src, "data:image/") {
        let (meta, payload) = rest.split_once(',')?;
        let mut parts = meta.split(';');
        let subtype = parts.next()?.trim().to_ascii_lowercase();
        let is_base64 = parts.any(|p| p.trim().eq_ignore_ascii_case("base64"));
        if !is_base64 {
            return None;
        }
        let format_hint = match subtype.as_str() {
            "png" => "PNG",
            "jpeg" | "jpg" => "JPG",
            "gif" => "GIF",
            "webp" => "WEBP",
            "bmp" => "BMP",
            _ => return None,
        };
        let compact: Cow<'_, str> = if payload.bytes().any(|b| b.is_ascii_whitespace()) {
            Cow::Owned(
                payload
                    .chars()
                    .filter(|c| !c.is_ascii_whitespace())
                    .collect(),
            )
        } else {
            Cow::Borrowed(payload)
        };
        if compact.len() > MAX_EMBEDDED_IMAGE_BYTES * 4 / 3 + 16 {
            return None;
        }
        let bytes = base64_decode(&compact)?;
        if bytes.is_empty() || bytes.len() > MAX_EMBEDDED_IMAGE_BYTES {
            return None;
        }
        return Some(ParsedImageSource::Embedded {
            format_hint: format_hint.to_owned(),
            bytes,
        });
    }
    if src.contains("://") || src.starts_with("data:") || src.starts_with("//") {
        return None;
    }
    let clean = src.split(['?', '#']).next().unwrap_or(src).trim();
    if clean.is_empty() {
        return None;
    }
    Some(ParsedImageSource::RelativePath(clean.to_owned()))
}

pub(super) fn scan_tag(input: &str, start: usize) -> Option<(usize, &str)> {
    let bytes = input.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some((i + 1, &input[start + 1..i])),
            None => {}
        }
        i += 1;
    }
    None
}

pub(super) fn find_closing_tag(input: &str, from: usize, tag: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let needle = tag.as_bytes();
    let mut i = from;
    while i + 2 + needle.len() < bytes.len() {
        if bytes[i] == b'<'
            && bytes[i + 1] == b'/'
            && bytes[i + 2..i + 2 + needle.len()].eq_ignore_ascii_case(needle)
        {
            let mut j = i + 2 + needle.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'>' {
                return Some(j + 1);
            }
        }
        i += 1;
    }
    None
}

pub(super) fn extract_attr<'a>(attrs: &'a str, wanted: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = &attrs[name_start..i];
        if name.is_empty() {
            break;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let val = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let vstart = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                let out = &attrs[vstart..i];
                if i < bytes.len() {
                    i += 1;
                }
                Some(out)
            } else {
                let vstart = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' {
                    i += 1;
                }
                Some(&attrs[vstart..i])
            }
        } else {
            None
        };
        if name.eq_ignore_ascii_case(wanted) {
            return val;
        }
    }
    None
}

pub(super) fn decode_entities(input: &str) -> Cow<'_, str> {
    if !input.contains('&') {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';').filter(|&pos| pos > 0 && pos <= 12)
            && let Some(decoded) = decode_entity(&after[..semi])
        {
            out.push_str(&decoded);
            rest = &after[semi + 1..];
            continue;
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn decode_entity(ent: &str) -> Option<String> {
    if let Some(num) = ent.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        return char::from_u32(code).map(|c| c.to_string());
    }
    let ch = match ent {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "middot" => "·",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "copy" => "©",
        _ => return None,
    };
    Some(ch.to_owned())
}

pub(super) fn append_collapsed_ws(dest: &mut String, src: &str) {
    let mut prev_ws = dest.is_empty() || dest.ends_with(char::is_whitespace);
    for ch in src.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                dest.push(' ');
                prev_ws = true;
            }
        } else {
            dest.push(ch);
            prev_ws = false;
        }
    }
}

pub(super) fn normalize_ws(text: &str) -> String {
    let mut out = String::new();
    append_collapsed_ws(&mut out, text);
    out.trim().to_owned()
}

fn strip_ascii_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Scans a `<script>` body for quoted `data:image/*;base64,...` strings (such
/// as self-contained comparison reports that populate `<img>` from JS arrays),
/// returning `(inferred_label, ParsedImageSource)` pairs up to `limit`.
pub(super) fn extract_script_data_images(
    script: &str,
    limit: usize,
) -> Vec<(String, ParsedImageSource)> {
    if limit == 0 || !script.contains("data:image/") && !script.contains("DATA:IMAGE/") {
        return Vec::new();
    }
    let bytes = script.as_bytes();
    let mut out = Vec::new();
    let mut active_key = String::new();
    let mut i = 0usize;
    while i < bytes.len() && out.len() < limit {
        let q = bytes[i];
        if q == b'"' || q == b'\'' {
            let start = i + 1;
            if script
                .get(start..start + 11)
                .is_some_and(|head| head.eq_ignore_ascii_case("data:image/"))
            {
                let mut end = start;
                while end < bytes.len() && bytes[end] != q {
                    end += 1;
                }
                if end < bytes.len() {
                    let direct_key = infer_script_image_label(script, i);
                    if !direct_key.is_empty() {
                        active_key = direct_key;
                    }
                    let uri = &script[start..end];
                    if let Some(source) = parse_image_src(uri) {
                        out.push((active_key.clone(), source));
                    }
                    i = end + 1;
                    continue;
                }
            }
        } else if q == b'}' {
            active_key.clear();
        }
        i += 1;
    }
    out
}

/// Infers a short human-readable key/label immediately preceding a JS/JSON
/// quoted `data:image/...` string (for example `"1440":[["data:image/..."` or
/// `"01001":"data:image/..."`).
fn infer_script_image_label(script: &str, quote_pos: usize) -> String {
    let mut window_start = quote_pos.saturating_sub(128);
    while window_start < quote_pos && !script.is_char_boundary(window_start) {
        window_start += 1;
    }
    let before = &script[window_start..quote_pos];
    let Some(colon) = before.rfind(':') else {
        return String::new();
    };
    let after_colon = before[colon + 1..].trim();
    if !after_colon
        .chars()
        .all(|c| matches!(c, '[' | '{' | ',' | ' ' | '\t' | '\n' | '\r'))
    {
        return String::new();
    }
    let key_part = before[..colon].trim_end();
    if let Some(q) = key_part.bytes().last().filter(|&b| b == b'"' || b == b'\'') {
        let inner = &key_part[..key_part.len() - 1];
        if let Some(open) = inner.rfind(q as char) {
            let key = inner[open + 1..].trim();
            if !key.is_empty() && key.len() <= 48 && !key.contains("data:image/") {
                return key.to_owned();
            }
        }
    }
    String::new()
}

/// Collapses long inline `data:*;base64,...` blobs in HTML source text so the
/// Source view stays fast and readable on minified multi-megabyte reports.
pub(super) fn sanitize_html_source_for_display(input: &str, max_output_bytes: usize) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len().min(max_output_bytes));
    let mut i = 0usize;
    while i < bytes.len() && out.len() < max_output_bytes {
        if bytes[i].eq_ignore_ascii_case(&b'd')
            && input
                .get(i..i + 5)
                .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
            && let Some(semi_rel) = input[i..].get(..64).and_then(|h| h.find(";base64,"))
        {
            let prefix_end = i + semi_rel + ";base64,".len();
            let mut end = prefix_end;
            while end < bytes.len() {
                let b = bytes[end];
                if b.is_ascii_alphanumeric()
                    || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_' | b' ' | b'\n' | b'\r')
                {
                    end += 1;
                } else {
                    break;
                }
            }
            let payload_len = end.saturating_sub(prefix_end);
            if payload_len >= SOURCE_COLLAPSE_MIN_B64_LEN {
                out.push_str(&input[i..prefix_end]);
                let approx_bytes = payload_len * 3 / 4;
                let size = crate::app::file_preview_image::format_byte_size(approx_bytes);
                out.push_str(&format!("<... {size} base64 omitted ...>"));
                i = end;
                continue;
            }
        }
        let next = input[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&input[i..i + next]);
        i += next;
    }
    out
}
