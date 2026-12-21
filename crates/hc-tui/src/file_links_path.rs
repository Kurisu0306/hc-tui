//! Path resolution, home shortening, and parameterized external opener
//! execution for file links.

use std::process::{Command, Stdio};
use std::sync::Arc;

/// Injectable external-opener hook for `ui.file_link_opener` (and tests).
/// Receives the already-substituted `argv` (program + args, no shell).
pub(crate) type ExternalOpener = Arc<dyn Fn(&[String]) -> Result<(), String> + Send + Sync>;

/// True when `path` carries a raster image file extension supported by the
/// built-in image preview decoder.
pub(crate) fn is_image_path(path: &str) -> bool {
    has_extension_in(path, &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
}

/// True when `path` carries an audio file extension supported by the built-in
/// audio preview decoder and player.
pub(crate) fn is_audio_path(path: &str) -> bool {
    has_extension_in(path, &["mp3", "wav", "ogg", "flac"])
}

/// True when `path` carries an HTML file extension handled by the built-in
/// HTML report previewer.
pub(crate) fn is_html_path(path: &str) -> bool {
    has_extension_in(path, &["html", "htm"])
}

fn has_extension_in(path: &str, exts: &[&str]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if stem.is_empty() {
        return false;
    }
    exts.iter().any(|known| ext.eq_ignore_ascii_case(known))
}

/// Resolves a parsed path against an optional `cwd` and target `home`, then
/// lexically normalizes `.` and `..` segments without touching the filesystem.
pub(crate) fn resolve_path(raw_path: &str, cwd: Option<&str>, home: Option<&str>) -> String {
    let expanded = if raw_path == "~" || raw_path == "$HOME" {
        home.map(str::to_owned)
            .unwrap_or_else(|| raw_path.to_owned())
    } else if let Some(rest) = raw_path
        .strip_prefix("~/")
        .or_else(|| raw_path.strip_prefix("$HOME/"))
    {
        match home.filter(|h| !h.is_empty()) {
            Some(home) => join_unix(home, rest),
            None => raw_path.to_owned(),
        }
    } else if raw_path == "$PWD" {
        cwd.map(str::to_owned)
            .unwrap_or_else(|| raw_path.to_owned())
    } else if let Some(rest) = raw_path.strip_prefix("$PWD/") {
        match cwd.filter(|c| !c.is_empty()) {
            Some(cwd) => join_unix(cwd, rest),
            None => rest.to_owned(),
        }
    } else if raw_path.starts_with('/') {
        raw_path.to_owned()
    } else if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
        join_unix(cwd, raw_path)
    } else {
        raw_path.to_owned()
    };
    normalize_lexical(&expanded)
}

/// Shortens a resolved absolute path by replacing a leading `home` prefix with
/// `~` for display in modal headers and hover hints.
pub(crate) fn display_path_with_home(resolved: &str, home: Option<&str>) -> String {
    if let Some(home) = home.filter(|h| !h.is_empty() && *h != "/") {
        let trimmed = home.trim_end_matches('/');
        if resolved == trimmed {
            return "~".to_owned();
        }
        if let Some(rest) = resolved
            .strip_prefix(trimmed)
            .and_then(|s| s.strip_prefix('/'))
        {
            return format!("~/{rest}");
        }
    }
    resolved.to_owned()
}

/// Substitutes `{path}`, `{line}`, `{end_line}`, `{col}`, and `{machine}` into
/// a configured opener `argv` template without invoking a shell.
pub(crate) fn expand_opener_argv(
    template: &[String],
    resolved_path: &str,
    line: Option<u32>,
    end_line: Option<u32>,
    column: Option<u32>,
    machine: Option<&str>,
) -> Option<Vec<String>> {
    if template.is_empty() || template[0].trim().is_empty() {
        return None;
    }
    let line_str = line.unwrap_or(1).to_string();
    let end_str = end_line.or(line).unwrap_or(1).to_string();
    let col_str = column.unwrap_or(1).to_string();
    let machine_str = machine.unwrap_or("local");
    let expanded = template
        .iter()
        .map(|arg| {
            arg.replace("{path}", resolved_path)
                .replace("{line}", &line_str)
                .replace("{end_line}", &end_str)
                .replace("{col}", &col_str)
                .replace("{machine}", machine_str)
        })
        .collect();
    Some(expanded)
}

/// True when any argument in `template` explicitly references `{machine}`.
pub(crate) fn opener_supports_remote(template: &[String]) -> bool {
    template.iter().any(|arg| arg.contains("{machine}"))
}

/// Spawns a configured external opener `argv` directly (no shell), detaching
/// stdio and reaping the child off-thread so repeated clicks leave no zombies.
pub(crate) fn spawn_external_opener(argv: &[String]) -> Result<(), String> {
    let Some((program, args)) = argv.split_first() else {
        return Err("external file opener is not configured".to_owned());
    };
    if program.trim().is_empty() {
        return Err("external file opener program is empty".to_owned());
    }
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("{program}: {err}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn join_unix(base: &str, rel: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{rel}")
    } else {
        format!("{base}/{rel}")
    }
}

fn normalize_lexical(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if let Some(&last) = parts.last()
                    && last != ".."
                {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    if absolute {
        format!("/{}", parts.join("/"))
    } else if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    }
}

pub(super) fn looks_like_file_path(path: &str, has_loc: bool) -> bool {
    if path.is_empty()
        || path == "/"
        || path == "."
        || path == ".."
        || path.starts_with("//")
        || path.starts_with("/*")
        || path.ends_with('/')
    {
        return false;
    }
    if path
        .strip_prefix("~/")
        .or_else(|| path.strip_prefix("./"))
        .or_else(|| path.strip_prefix("../"))
        .or_else(|| path.strip_prefix("$HOME/"))
        .or_else(|| path.strip_prefix("$PWD/"))
        .is_some_and(|rest| !rest.is_empty())
    {
        return true;
    }
    if let Some(rest) = path.strip_prefix('/') {
        let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        let Some(&last) = segments.last() else {
            return false;
        };
        return segments.len() >= 2
            || has_loc
            || has_alpha_extension(last)
            || is_known_extensionless(last);
    }
    if let Some(at_pos) = path.find('@')
        && path.find('/').is_none_or(|slash| at_pos < slash)
    {
        return false;
    }
    if path.contains('/') {
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        // Reject non-file URI schemes such as `mailto:a/b`, `data:image/png,...`,
        // or `s3:bucket/key` so they are never joined onto `cwd`.
        if let Some(first) = segments.first()
            && first.contains(':')
            && !(first.len() == 2
                && first.as_bytes()[0].is_ascii_alphabetic()
                && first.ends_with(':'))
        {
            return false;
        }
        if segments.len() < 2
            || segments
                .iter()
                .all(|seg| seg.bytes().all(|b| b.is_ascii_digit()))
        {
            return false;
        }
        let last = *segments.last().unwrap_or(&"");
        return has_loc
            || has_alpha_extension(last)
            || is_known_extensionless(last)
            || segments.len() >= 3;
    }
    if has_loc {
        return has_alpha_extension(path) || is_known_extensionless(path);
    }
    is_known_extensionless(path) || has_known_bare_extension(path)
}

fn has_alpha_extension(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && (1..=12).contains(&ext.len())
        && ext.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_known_extensionless(name: &str) -> bool {
    matches!(
        name,
        "Makefile"
            | "GNUmakefile"
            | "Dockerfile"
            | "Containerfile"
            | "Justfile"
            | "justfile"
            | "README"
            | "LICENSE"
            | "CHANGELOG"
            | "Gemfile"
            | "Rakefile"
            | "Brewfile"
            | "Procfile"
            | "Vagrantfile"
    )
}

fn has_known_bare_extension(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if stem.is_empty() || ext.is_empty() {
        return false;
    }
    const EXTS: &[&str] = &[
        "rs", "py", "md", "txt", "toml", "json", "jsonl", "yaml", "yml", "sh", "bash", "zsh",
        "fish", "js", "mjs", "cjs", "ts", "tsx", "jsx", "go", "c", "h", "cc", "cpp", "hpp", "java",
        "kt", "swift", "rb", "php", "lua", "zig", "nix", "sql", "css", "scss", "html", "htm",
        "xml", "svg", "png", "jpg", "jpeg", "gif", "webp", "bmp", "mp3", "wav", "ogg", "flac",
        "ini", "cfg", "conf", "env", "lock", "log", "csv", "diff", "patch", "proto", "graphql",
        "vue", "svelte",
    ];
    EXTS.iter().any(|known| ext.eq_ignore_ascii_case(known))
}
