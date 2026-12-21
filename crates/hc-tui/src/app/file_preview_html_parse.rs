//! Pure-Rust bounded HTML parser for the Quick Preview modal.
//!
//! Extracts document title, readable text outline (headings, paragraphs, lists,
//! tables, image markers) and up to `MAX_HTML_IMAGES` embedded (`data:image/*`)
//! or relative-path images paired with their enclosing section heading, context
//! note, and `<figcaption>` / `alt` caption. Skips `<script>`, `<style>`,
//! `<noscript>`, `<template>`, `<svg>`, and HTML comments.

pub(super) use super::file_preview_html_tokens::ParsedImageSource;
use super::file_preview_html_tokens::{
    append_collapsed_ws, decode_entities, extract_attr, extract_script_data_images,
    find_closing_tag, normalize_ws, parse_image_src, scan_tag,
};

/// Maximum number of images extracted from a single HTML document.
pub(super) const MAX_HTML_IMAGES: usize = 64;
/// Maximum number of extracted reader lines retained for display.
const MAX_READER_LINES: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParsedHtmlImage {
    pub section_heading: String,
    pub section_note: String,
    pub caption: String,
    pub source: ParsedImageSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParsedHtml {
    pub title: String,
    pub reader_lines: Vec<String>,
    pub images: Vec<ParsedHtmlImage>,
}

/// Parses raw HTML text into a readable outline and extracted image descriptors.
pub(super) fn parse_html(input: &str) -> ParsedHtml {
    let mut state = ParseState::default();
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some(skip_tag) = state.skip_until {
            if let Some(end) = find_closing_tag(input, i, skip_tag) {
                if skip_tag == "script" {
                    let close_start = input[i..end].rfind("</").map_or(end, |rel| i + rel);
                    state.collect_script_images(&input[i..close_start]);
                }
                state.skip_until = None;
                i = end;
            } else {
                break;
            }
            continue;
        }
        if bytes[i] == b'<' {
            if input[i..].starts_with("<!--") {
                i = input[i + 4..]
                    .find("-->")
                    .map_or(bytes.len(), |rel| i + 4 + rel + 3);
                continue;
            }
            if input[i..].starts_with("<![CDATA[") {
                if let Some(rel) = input[i + 9..].find("]]>") {
                    state.push_text(&input[i + 9..i + 9 + rel], false);
                    i = i + 9 + rel + 3;
                } else {
                    break;
                }
                continue;
            }
            if let Some((tag_end, raw_tag)) = scan_tag(input, i) {
                state.handle_tag(raw_tag);
                i = tag_end;
                continue;
            }
        }
        let next_lt = bytes[i + 1..]
            .iter()
            .position(|&b| b == b'<')
            .map_or(bytes.len(), |rel| i + 1 + rel);
        state.push_text(&input[i..next_lt], true);
        i = next_lt;
    }
    state.finish()
}

#[derive(Default)]
struct ParseState {
    skip_until: Option<&'static str>,
    in_title: bool,
    title: String,
    in_heading: Option<u8>,
    heading_buf: String,
    in_paragraph: bool,
    paragraph_buf: String,
    in_figure: bool,
    figure_caption: String,
    figure_image_indices: Vec<usize>,
    in_figcaption: bool,
    figcaption_buf: String,
    in_tr: bool,
    in_cell: bool,
    cell_buf: String,
    row_cells: Vec<String>,
    in_pre: bool,
    current_heading: String,
    current_note: String,
    current_line: String,
    reader_lines: Vec<String>,
    images: Vec<ParsedHtmlImage>,
}

impl ParseState {
    fn handle_tag(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
            return;
        }
        let closing = trimmed.starts_with('/');
        let body = if closing {
            trimmed[1..].trim_start()
        } else {
            trimmed
        };
        let name_end = body
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(body.len());
        let name = body[..name_end].to_ascii_lowercase();
        let attr_str = &body[name_end..];
        let self_closing = trimmed.ends_with('/');

        if closing {
            self.handle_close_tag(&name);
            return;
        }
        match name.as_str() {
            "script" | "style" | "noscript" | "template" | "svg" if !self_closing => {
                self.skip_until = Some(match name.as_str() {
                    "script" => "script",
                    "style" => "style",
                    "noscript" => "noscript",
                    "template" => "template",
                    _ => "svg",
                });
            }
            "title" if !self_closing => self.in_title = true,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush_line();
                self.in_heading = Some(name.as_bytes()[1].saturating_sub(b'0'));
                self.heading_buf.clear();
            }
            "p" => {
                self.flush_line();
                self.in_paragraph = true;
                self.paragraph_buf.clear();
            }
            "section" | "article" => {
                self.flush_line();
                self.current_note.clear();
            }
            "figure" => {
                self.flush_line();
                self.in_figure = true;
                self.figure_caption.clear();
                self.figure_image_indices.clear();
            }
            "figcaption" => {
                self.in_figcaption = true;
                self.figcaption_buf.clear();
            }
            "br" => self.flush_line(),
            "hr" => {
                self.flush_line();
                self.push_reader_line("────────────────────────────────".to_owned());
            }
            "li" => {
                self.flush_line();
                self.current_line.push_str("• ");
            }
            "tr" => {
                self.flush_line();
                self.in_tr = true;
                self.row_cells.clear();
            }
            "td" | "th" => {
                self.in_cell = true;
                self.cell_buf.clear();
            }
            "pre" => {
                self.flush_line();
                self.in_pre = true;
            }
            "div" | "header" | "footer" | "main" | "nav" | "blockquote" | "ul" | "ol" | "table" => {
                self.flush_line();
            }
            "button" | "option" | "a" => {
                if !self.current_line.trim().is_empty()
                    && !self.current_line.ends_with(" \u{00b7} ")
                {
                    let trimmed_len = self.current_line.trim_end().len();
                    self.current_line.truncate(trimmed_len);
                    self.current_line.push_str(" \u{00b7} ");
                }
            }
            "span" | "small" | "label" => {
                if !self.current_line.is_empty()
                    && !self.current_line.ends_with(char::is_whitespace)
                {
                    self.current_line.push(' ');
                }
            }
            "img" => self.handle_img(attr_str),
            _ => {}
        }
    }

    fn handle_close_tag(&mut self, name: &str) {
        match name {
            "title" => self.in_title = false,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if let Some(level) = self.in_heading.take() {
                    let text = normalize_ws(&self.heading_buf);
                    if !text.is_empty() {
                        if self.title.is_empty() && level == 1 {
                            self.title = text.clone();
                        }
                        self.current_heading = text.clone();
                        self.current_note.clear();
                        let hashes = "#".repeat(usize::from(level.min(4)));
                        self.push_blank_if_needed();
                        self.push_reader_line(format!("{hashes} {text}"));
                    }
                    self.heading_buf.clear();
                }
            }
            "p" => {
                self.flush_line();
                if self.in_paragraph {
                    let note = normalize_ws(&self.paragraph_buf);
                    if !note.is_empty() && !self.in_figure {
                        self.current_note = note;
                    }
                    self.in_paragraph = false;
                    self.paragraph_buf.clear();
                }
            }
            "figcaption" => {
                self.in_figcaption = false;
                let cap = normalize_ws(&self.figcaption_buf);
                self.figcaption_buf.clear();
                if !cap.is_empty() {
                    self.figure_caption = cap.clone();
                    for &idx in &self.figure_image_indices {
                        if let Some(img) = self.images.get_mut(idx) {
                            img.caption = cap.clone();
                        }
                    }
                }
            }
            "figure" => {
                self.in_figure = false;
                self.figure_caption.clear();
                self.figure_image_indices.clear();
                self.flush_line();
            }
            "td" | "th" => {
                if self.in_cell {
                    let cell = normalize_ws(&self.cell_buf);
                    self.row_cells.push(cell);
                    self.cell_buf.clear();
                    self.in_cell = false;
                }
            }
            "tr" => {
                if self.in_cell {
                    let cell = normalize_ws(&self.cell_buf);
                    self.row_cells.push(cell);
                    self.cell_buf.clear();
                    self.in_cell = false;
                }
                if self.in_tr {
                    self.in_tr = false;
                    if self.row_cells.iter().any(|c| !c.is_empty()) {
                        self.push_reader_line(self.row_cells.join(" │ "));
                    }
                    self.row_cells.clear();
                }
            }
            "pre" => {
                self.flush_line();
                self.in_pre = false;
            }
            "li" | "div" | "section" | "article" | "header" | "footer" | "blockquote" | "nav"
            | "ul" | "ol" | "table" => self.flush_line(),
            _ => {}
        }
    }

    fn handle_img(&mut self, attr_str: &str) {
        let Some(src_raw) = extract_attr(attr_str, "src") else {
            return;
        };
        let src = decode_entities(src_raw);
        let alt = extract_attr(attr_str, "alt")
            .or_else(|| extract_attr(attr_str, "title"))
            .map(|s| normalize_ws(&decode_entities(s)))
            .unwrap_or_default();
        let caption = if self.in_figure && !self.figure_caption.is_empty() {
            self.figure_caption.clone()
        } else {
            alt
        };
        let Some(source) = parse_image_src(src.trim()) else {
            return;
        };
        if self.images.len() < MAX_HTML_IMAGES {
            let idx = self.images.len();
            self.images.push(ParsedHtmlImage {
                section_heading: self.current_heading.clone(),
                section_note: self.current_note.clone(),
                caption: caption.clone(),
                source,
            });
            if self.in_figure {
                self.figure_image_indices.push(idx);
            }
            let marker = if caption.is_empty() {
                format!("[Image {}]", idx + 1)
            } else {
                format!("[Image {}: {caption}]", idx + 1)
            };
            self.flush_line();
            self.push_reader_line(marker);
        }
    }

    fn collect_script_images(&mut self, script: &str) {
        let remaining = MAX_HTML_IMAGES.saturating_sub(self.images.len());
        if remaining == 0 {
            return;
        }
        let mut label_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for (raw_label, source) in extract_script_data_images(script, remaining) {
            if self.images.iter().any(|existing| existing.source == source) {
                continue;
            }
            let caption = if raw_label.is_empty() {
                String::new()
            } else {
                let count = label_counts.entry(raw_label.clone()).or_insert(0);
                *count += 1;
                if *count > 1 {
                    format!("{raw_label} #{count}")
                } else {
                    raw_label
                }
            };
            self.images.push(ParsedHtmlImage {
                section_heading: self.current_heading.clone(),
                section_note: self.current_note.clone(),
                caption,
                source,
            });
            if self.images.len() >= MAX_HTML_IMAGES {
                break;
            }
        }
    }

    fn push_text(&mut self, raw: &str, decode: bool) {
        if raw.is_empty() {
            return;
        }
        let text: std::borrow::Cow<'_, str> = if decode {
            decode_entities(raw)
        } else {
            std::borrow::Cow::Borrowed(raw)
        };
        if self.in_title {
            self.title.push_str(&text);
            return;
        }
        if self.in_heading.is_some() {
            self.heading_buf.push_str(&text);
            return;
        }
        if self.in_figcaption {
            self.figcaption_buf.push_str(&text);
            return;
        }
        if self.in_cell {
            self.cell_buf.push_str(&text);
            return;
        }
        if self.in_paragraph {
            self.paragraph_buf.push_str(&text);
        }
        if self.in_pre {
            for (idx, part) in text.split('\n').enumerate() {
                if idx > 0 {
                    self.flush_line();
                }
                self.current_line.push_str(part.trim_end_matches('\r'));
            }
            return;
        }
        append_collapsed_ws(&mut self.current_line, &text);
    }

    fn flush_line(&mut self) {
        let trimmed = self.current_line.trim();
        if !trimmed.is_empty() && trimmed != "•" {
            self.push_reader_line(trimmed.to_owned());
        }
        self.current_line.clear();
    }

    fn push_blank_if_needed(&mut self) {
        if self
            .reader_lines
            .last()
            .is_some_and(|last| !last.is_empty())
            && self.reader_lines.len() < MAX_READER_LINES
        {
            self.reader_lines.push(String::new());
        }
    }

    fn push_reader_line(&mut self, line: String) {
        if self.reader_lines.len() < MAX_READER_LINES {
            self.reader_lines.push(line);
        }
    }

    fn finish(mut self) -> ParsedHtml {
        self.flush_line();
        ParsedHtml {
            title: normalize_ws(&self.title),
            reader_lines: self.reader_lines,
            images: self.images,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_title_sections_tables_entities_and_embedded_images() {
        let png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
        let html = format!(
            r#"<!doctype html><html><head><title>Review &amp; Report</title>
            <style>body {{ color: red; }}</style><script>alert(1)</script></head>
            <body><section><h2>Header &lt;1&gt;</h2><p>Before vs after check.</p>
            <figure><figcaption>Before shot</figcaption><img src="data:image/png;base64,{png_b64}" alt="ignored"></figure>
            <figure><img src="shots/after.png" alt="After shot"><figcaption>After caption</figcaption></figure>
            <table><tr><th>Item</th><th>Status</th></tr><tr><td>Build</td><td>OK</td></tr></table>
            </section></body></html>"#
        );
        let parsed = parse_html(&html);
        assert_eq!(parsed.title, "Review & Report");
        assert!(!parsed.reader_lines.iter().any(|l| l.contains("alert")));
        assert!(parsed.reader_lines.iter().any(|l| l == "## Header <1>"));
        assert!(
            parsed
                .reader_lines
                .iter()
                .any(|l| l == "Before vs after check.")
        );
        assert!(parsed.reader_lines.iter().any(|l| l == "Build │ OK"));
        assert_eq!(parsed.images.len(), 2);
        assert_eq!(parsed.images[0].section_heading, "Header <1>");
        assert_eq!(parsed.images[0].section_note, "Before vs after check.");
        assert_eq!(parsed.images[0].caption, "Before shot");
        assert!(matches!(
            parsed.images[0].source,
            ParsedImageSource::Embedded { .. }
        ));
        assert_eq!(parsed.images[1].caption, "After caption");
        assert_eq!(
            parsed.images[1].source,
            ParsedImageSource::RelativePath("shots/after.png".into())
        );
    }

    #[test]
    fn extracts_script_embedded_images_separates_nav_buttons_and_collapses_source_b64() {
        let png_a = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
        let png_b = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let html = format!(
            r#"<!doctype html><title>Comparison</title>
            <nav><button>Desktop</button><button>Mobile</button><button>Diff</button></nav>
            <img id="stage" alt="empty">
            <script>const shots = {{"1440":[["data:image/png;base64,{png_a}","data:image/png;base64,{png_b}"]]}};</script>"#
        );
        let parsed = parse_html(&html);
        assert!(
            parsed
                .reader_lines
                .iter()
                .any(|l| l == "Desktop · Mobile · Diff"),
            "{:?}",
            parsed.reader_lines
        );
        assert_eq!(parsed.images.len(), 2);
        assert_eq!(parsed.images[0].caption, "1440");
        assert_eq!(parsed.images[1].caption, "1440 #2");

        let huge_b64 = "A".repeat(400);
        let src = format!(r#"<img src="data:image/jpeg;base64,{huge_b64}" alt="x">"#);
        let display =
            super::super::file_preview_html_tokens::sanitize_html_source_for_display(&src, 1024);
        assert!(display.contains("base64 omitted"), "{display}");
        assert!(display.contains(r#"alt="x">"#), "{display}");
    }
}
