use super::*;

#[test]
fn parse_file_uri_handles_fragments_colons_encoding_and_rejects_remote_hosts() {
    assert_eq!(
        parse_file_uri("file:///home/user/repo/src/store.py#L1348-L1354"),
        Some(FileLink {
            raw: "file:///home/user/repo/src/store.py#L1348-L1354".into(),
            path: "/home/user/repo/src/store.py".into(),
            line: Some(1348),
            end_line: Some(1354),
            column: None,
        })
    );
    assert_eq!(
        parse_file_uri("file://localhost/tmp/my%20doc%20%E4%B8%AD%E6%96%87.md#L53-67"),
        Some(FileLink {
            raw: "file://localhost/tmp/my%20doc%20%E4%B8%AD%E6%96%87.md#L53-67".into(),
            path: "/tmp/my doc \u{4e2d}\u{6587}.md".into(),
            line: Some(53),
            end_line: Some(67),
            column: None,
        })
    );
    assert_eq!(
        parse_file_uri("file:///tmp/app.rs:42:7"),
        Some(FileLink {
            raw: "file:///tmp/app.rs:42:7".into(),
            path: "/tmp/app.rs".into(),
            line: Some(42),
            end_line: None,
            column: Some(7),
        })
    );
    assert_eq!(parse_file_uri("file://remote-host/etc/passwd"), None);
    assert_eq!(parse_file_uri("file:///tmp/bad%00null.txt"), None);
    assert_eq!(parse_file_uri("file:///tmp/bad%zz.txt"), None);
    assert_eq!(parse_file_uri("file:///"), None);
    assert_eq!(parse_file_uri("javascript:alert(1)"), None);

    // Single-slash `file:/` and Codex `sandbox:/` URIs resolve as absolute paths.
    assert_eq!(
        parse_file_uri("sandbox:/mnt/data/sample.jpg"),
        Some(FileLink {
            raw: "sandbox:/mnt/data/sample.jpg".into(),
            path: "/mnt/data/sample.jpg".into(),
            line: None,
            end_line: None,
            column: None,
        })
    );
    assert_eq!(
        parse_file_uri("file:///home/alice/repo/sandbox:/home/alice/repo/art.png"),
        Some(FileLink {
            raw: "file:///home/alice/repo/sandbox:/home/alice/repo/art.png".into(),
            path: "/home/alice/repo/art.png".into(),
            line: None,
            end_line: None,
            column: None,
        })
    );
    assert_eq!(
        parse_plain_file_token("sandbox:/home/alice/shot.png"),
        Some(FileLink {
            raw: "sandbox:/home/alice/shot.png".into(),
            path: "/home/alice/shot.png".into(),
            line: None,
            end_line: None,
            column: None,
        })
    );
    assert_eq!(parse_plain_file_token("data:image/png;base64,AAA"), None);
    assert_eq!(parse_plain_file_token("vscode:ext/foo.png"), None);
    assert_eq!(
        parse_plain_file_token("screenshot.png").map(|l| l.path),
        Some("screenshot.png".into())
    );
    assert!(is_image_path("/tmp/photo.JPG"));
    assert!(is_image_path("diagram.webp"));
    assert!(!is_image_path("src/main.rs"));
}

#[test]
fn plain_text_file_paths_extract_ranges_columns_and_ignore_non_paths() {
    let line = "see (src/services/registry_store.py:1348-1354) and ~/work/docs/SKILL.md:1-18.";
    let first_start = line.find("src/services").unwrap();
    assert_eq!(
        file_link_at_byte(line, first_start + 5),
        Some(FileLink {
            raw: "src/services/registry_store.py:1348-1354".into(),
            path: "src/services/registry_store.py".into(),
            line: Some(1348),
            end_line: Some(1354),
            column: None,
        })
    );
    let second_start = line.find("~/work").unwrap();
    assert_eq!(
        file_link_at_byte(line, second_start + 10),
        Some(FileLink {
            raw: "~/work/docs/SKILL.md:1-18".into(),
            path: "~/work/docs/SKILL.md".into(),
            line: Some(1),
            end_line: Some(18),
            column: None,
        })
    );

    // Full-width CJK punctuation around a path.
    let cjk = "\u{53c2}\u{8003}\u{ff08}crates/hc-tui/src/lib.rs:42:7\u{ff09}\u{3002}";
    let cjk_pos = cjk.find("crates/").unwrap() + 4;
    assert_eq!(
        file_link_at_byte(cjk, cjk_pos),
        Some(FileLink {
            raw: "crates/hc-tui/src/lib.rs:42:7".into(),
            path: "crates/hc-tui/src/lib.rs".into(),
            line: Some(42),
            end_line: None,
            column: Some(7),
        })
    );

    // Compiler output with trailing colon.
    let diag = "error at src/main.rs:12:3: expected semicolon";
    let diag_pos = diag.find("src/main.rs").unwrap() + 2;
    assert_eq!(
        file_link_at_byte(diag, diag_pos),
        Some(FileLink {
            raw: "src/main.rs:12:3".into(),
            path: "src/main.rs".into(),
            line: Some(12),
            end_line: None,
            column: Some(3),
        })
    );

    // Non-paths must not trigger file preview.
    for non_path in [
        "v0.1.41",
        "12/31",
        "2026/12/17",
        "github.com",
        "user@example.com",
        "git@github.com:org/repo.git",
        "12:30",
        "hello",
    ] {
        assert_eq!(
            file_link_at_byte(non_path, 1),
            None,
            "unexpected match for {non_path:?}"
        );
    }
}

#[test]
fn resolve_pane_link_prefers_osc8_and_handles_wrapped_lines() {
    let mut vt = hc_vt::Vt::new(24, 6, 1024);
    vt.feed(b"\x1b]8;;file:///work/docs/SKILL.md#L53-L67\x1b\\#L53-L67\x1b]8;;\x1b\\\r\n");
    vt.feed(b"see ~/projects/demo/src/long_module_name.rs:10-20 ok\r\n");
    vt.feed(b"\x1b]8;;javascript:alert(1)\x1b\\src/safe.rs:1\x1b]8;;\x1b\\");

    // Row 0: OSC 8 `file://` URI with short `#L53-L67` anchor text.
    assert_eq!(
        resolve_pane_link(&vt, 2, 0),
        Some(ResolvedLink::File(FileLink {
            raw: "file:///work/docs/SKILL.md#L53-L67".into(),
            path: "/work/docs/SKILL.md".into(),
            line: Some(53),
            end_line: Some(67),
            column: None,
        }))
    );

    // Row 1..3: wrapped plain-text path clicked on continuation row 2.
    assert_eq!(
        resolve_pane_link(&vt, 4, 2),
        Some(ResolvedLink::File(FileLink {
            raw: "~/projects/demo/src/long_module_name.rs:10-20".into(),
            path: "~/projects/demo/src/long_module_name.rs".into(),
            line: Some(10),
            end_line: Some(20),
            column: None,
        }))
    );

    // Explicit unsafe OSC 8 scheme does not fall back to plain text underneath.
    assert_eq!(resolve_pane_link(&vt, 2, 4), None);

    // OSC 8 `file://` URI without `#L` inherits line/range from visible label.
    let mut vt2 = hc_vt::Vt::new(40, 4, 1024);
    vt2.feed(b"\x1b]8;;file:///work/docs/SKILL.md\x1b\\#L53-L67\x1b]8;;\x1b\\\r\n");
    vt2.feed(b"\x1b]8;;file:///work/src/app.py\x1b\\src/app.py:10-20\x1b]8;;\x1b\\");
    assert_eq!(
        resolve_pane_link(&vt2, 2, 0),
        Some(ResolvedLink::File(FileLink {
            raw: "file:///work/docs/SKILL.md".into(),
            path: "/work/docs/SKILL.md".into(),
            line: Some(53),
            end_line: Some(67),
            column: None,
        }))
    );
    assert_eq!(
        resolve_pane_link(&vt2, 4, 1),
        Some(ResolvedLink::File(FileLink {
            raw: "file:///work/src/app.py".into(),
            path: "/work/src/app.py".into(),
            line: Some(10),
            end_line: Some(20),
            column: None,
        }))
    );
}

#[test]
fn resolve_path_expands_tilde_env_and_normalizes_dot_segments() {
    assert_eq!(
        resolve_path(
            "~/docs/../notes/readme.md",
            Some("/work"),
            Some("/home/alice")
        ),
        "/home/alice/notes/readme.md"
    );
    assert_eq!(
        resolve_path("src/./lib.rs", Some("/work/repo"), Some("/home/alice")),
        "/work/repo/src/lib.rs"
    );
    assert_eq!(
        resolve_path("$PWD/Cargo.toml", Some("/work/repo"), Some("/home/alice")),
        "/work/repo/Cargo.toml"
    );
    assert_eq!(
        resolve_path("$HOME/.config/herdr/config.toml", None, Some("/home/alice")),
        "/home/alice/.config/herdr/config.toml"
    );
    assert_eq!(
        display_path_with_home("/home/alice/repo/main.rs", Some("/home/alice")),
        "~/repo/main.rs"
    );
}

#[test]
fn expand_opener_argv_substitutes_all_placeholders() {
    let tpl = vec![
        "code".into(),
        "--remote".into(),
        "ssh-remote+{machine}".into(),
        "--goto".into(),
        "{path}:{line}:{col}".into(),
    ];
    assert!(opener_supports_remote(&tpl));
    assert_eq!(
        expand_opener_argv(
            &tpl,
            "/srv/app.py",
            Some(42),
            Some(50),
            Some(7),
            Some("node1")
        ),
        Some(vec![
            "code".into(),
            "--remote".into(),
            "ssh-remote+node1".into(),
            "--goto".into(),
            "/srv/app.py:42:7".into(),
        ])
    );
    assert!(!opener_supports_remote(&["code".into(), "{path}".into()]));
}

#[test]
fn detects_audio_paths_and_bare_filenames() {
    assert!(is_audio_path("track.mp3"));
    assert!(is_audio_path("/tmp/voice_note.WAV"));
    assert!(is_audio_path("assets/theme.ogg"));
    assert!(is_audio_path("music/mix.flac"));
    assert!(!is_audio_path(".mp3"));
    assert!(!is_audio_path("photo.png"));
    assert!(!is_audio_path("notes.txt"));

    let bare = parse_plain_file_token("alert.wav").expect("bare wav");
    assert_eq!(bare.path, "alert.wav");
    let mp3 = parse_plain_file_token("cue.mp3").expect("bare mp3");
    assert_eq!(mp3.path, "cue.mp3");
}

#[test]
fn detects_html_paths_bare_names_and_sandbox_html_links() {
    assert!(is_html_path("report.html"));
    assert!(is_html_path("/mnt/data/INDEX.HTM"));
    assert!(!is_html_path(".html"));
    assert!(!is_html_path("notes.txt"));
    assert!(!is_html_path("shot.png"));

    let line = "see review report (sandbox:/mnt/data/review-1221.html) now";
    let pos = line.find("sandbox:").unwrap() + 12;
    assert_eq!(
        file_link_at_byte(line, pos),
        Some(FileLink {
            raw: "sandbox:/mnt/data/review-1221.html".into(),
            path: "/mnt/data/review-1221.html".into(),
            line: None,
            end_line: None,
            column: None,
        })
    );
    assert_eq!(
        parse_plain_file_token("report.html").map(|l| l.path),
        Some("report.html".into())
    );
    assert_eq!(
        parse_plain_file_token("index.htm").map(|l| l.path),
        Some("index.htm".into())
    );
}
