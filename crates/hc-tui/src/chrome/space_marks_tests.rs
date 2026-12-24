use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use super::palette::Palette;
use super::space_marks::{
    SpaceMark, render_space_mark_cell, space_identity_mark, space_mark_color, space_mark_letter,
};
use super::text::display_width;
use crate::config::SpaceIdentityMarkStyle;

#[test]
fn space_mark_color_is_deterministic_normalized_and_never_red() {
    let cat = Palette::catppuccin();
    assert_eq!(space_mark_color("acme-shop", "ws-1", &cat), cat.green);
    assert_eq!(space_mark_color("api-server", "ws-2", &cat), cat.peach);
    assert_eq!(space_mark_color("remote-api", "ws-3", &cat), cat.mauve);
    assert_eq!(space_mark_color("staging-box", "ws-4", &cat), cat.mauve);
    assert_eq!(
        space_mark_color("acme-shop", "ws-1", &cat),
        space_mark_color("  ACME-SHOP \t", "ws-other", &cat)
    );
    assert_eq!(space_mark_color("   ", "ws-alpha", &cat), cat.mauve);
    assert_eq!(space_mark_color("", "ws-beta", &cat), cat.green);
    assert_ne!(
        space_mark_color("", "ws-alpha", &cat),
        space_mark_color("   ", "ws-beta", &cat)
    );

    let themes = [
        Palette::catppuccin(),
        Palette::catppuccin_latte(),
        Palette::terminal(),
        Palette::tokyo_night(),
        Palette::tokyo_night_day(),
        Palette::dracula(),
        Palette::nord(),
        Palette::gruvbox(),
        Palette::gruvbox_light(),
        Palette::one_dark(),
        Palette::one_light(),
        Palette::solarized(),
        Palette::solarized_light(),
        Palette::kanagawa(),
        Palette::kanagawa_lotus(),
        Palette::rose_pine(),
        Palette::rose_pine_dawn(),
        Palette::vesper(),
    ];
    let labels = [
        "acme-shop",
        "api-server",
        "remote-api",
        "staging-box",
        "payments",
        "infra",
        "",
        "   ",
    ];
    for palette in &themes {
        let allowed = [
            palette.teal,
            palette.blue,
            palette.mauve,
            palette.peach,
            palette.green,
            palette.yellow,
        ];
        for (idx, label) in labels.iter().enumerate() {
            let color = space_mark_color(label, &format!("ws-{idx}"), palette);
            assert!(allowed.contains(&color));
            assert_ne!(color, palette.red);
        }
    }
}

#[test]
fn space_mark_letter_extracts_single_cell_glyph_or_fallback() {
    let cases = [
        ("acme-shop", 'A'),
        ("  beta  ", 'B'),
        ("-acme", 'A'),
        ("[!]-ops", 'O'),
        ("42-ops", '4'),
        ("école", 'É'),
        ("über", 'Ü'),
        ("ßeta", '?'),
        ("中文", '?'),
        ("🚀", '?'),
        ("---", '?'),
        ("...", '?'),
        ("", '?'),
        ("   ", '?'),
    ];
    let mut utf8 = [0u8; 4];
    for (label, expected) in cases {
        let actual = space_mark_letter(label);
        assert_eq!(actual, expected, "label={label:?}");
        assert_eq!(display_width(actual.encode_utf8(&mut utf8)), 1);
    }

    let p = Palette::catppuccin();
    assert_eq!(
        space_identity_mark("acme-shop", "ws-1", SpaceIdentityMarkStyle::None, &p),
        None
    );
    assert_eq!(
        space_identity_mark("acme-shop", "ws-1", SpaceIdentityMarkStyle::Color, &p),
        Some(SpaceMark {
            glyph: '\u{25aa}',
            color: p.green
        })
    );
    assert_eq!(
        space_identity_mark("acme-shop", "ws-1", SpaceIdentityMarkStyle::Letter, &p),
        Some(SpaceMark {
            glyph: 'A',
            color: p.green
        })
    );
}

#[test]
fn render_space_mark_cell_handles_color_letter_themes_stale_and_fallbacks() {
    let dark = Palette::catppuccin();
    let light = Palette::catppuccin_latte();
    let term = Palette::terminal();
    let mark = SpaceMark {
        glyph: 'A',
        color: dark.green,
    };

    for palette in [&dark, &light] {
        let m = SpaceMark {
            glyph: 'A',
            color: palette.green,
        };
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        buf[(1, 0)].set_style(
            Style::default()
                .fg(Color::Yellow)
                .bg(Color::Red)
                .add_modifier(Modifier::UNDERLINED | Modifier::ITALIC),
        );
        render_space_mark_cell(
            &mut buf,
            1,
            0,
            m,
            SpaceIdentityMarkStyle::Letter,
            false,
            palette,
        );
        let c = &buf[(1, 0)];
        assert_eq!((c.symbol(), c.fg, c.bg), ("A", palette.panel_bg, m.color));
        assert_ne!(c.fg, c.bg);
        assert!(c.modifier.contains(Modifier::BOLD));
        assert!(
            !c.modifier
                .intersects(Modifier::REVERSED | Modifier::DIM | Modifier::UNDERLINED)
        );

        render_space_mark_cell(
            &mut buf,
            2,
            0,
            m,
            SpaceIdentityMarkStyle::Letter,
            true,
            palette,
        );
        let s = &buf[(2, 0)];
        assert_eq!(
            (s.symbol(), s.fg, s.bg),
            ("A", palette.panel_bg, palette.overlay0)
        );
        assert_ne!(s.fg, s.bg);
        assert!(s.modifier.contains(Modifier::BOLD | Modifier::DIM));
        assert!(!s.modifier.contains(Modifier::REVERSED));
    }

    let mut term_buf = Buffer::empty(Rect::new(0, 0, 3, 1));
    let tm = SpaceMark {
        glyph: 'A',
        color: term.green,
    };
    render_space_mark_cell(
        &mut term_buf,
        0,
        0,
        tm,
        SpaceIdentityMarkStyle::Letter,
        false,
        &term,
    );
    assert_eq!(
        (term_buf[(0, 0)].fg, term_buf[(0, 0)].bg),
        (tm.color, Color::Reset)
    );
    assert!(
        term_buf[(0, 0)]
            .modifier
            .contains(Modifier::BOLD | Modifier::REVERSED)
    );
    render_space_mark_cell(
        &mut term_buf,
        1,
        0,
        tm,
        SpaceIdentityMarkStyle::Letter,
        true,
        &term,
    );
    assert_eq!(
        (term_buf[(1, 0)].fg, term_buf[(1, 0)].bg),
        (term.overlay0, Color::Reset)
    );
    assert!(
        term_buf[(1, 0)]
            .modifier
            .contains(Modifier::BOLD | Modifier::REVERSED | Modifier::DIM)
    );

    let mut color_buf = Buffer::empty(Rect::new(0, 0, 3, 1));
    color_buf[(0, 0)].set_bg(dark.surface0);
    color_buf[(1, 0)].set_bg(dark.surface0);
    let sq = SpaceMark {
        glyph: '\u{25aa}',
        color: dark.green,
    };
    render_space_mark_cell(
        &mut color_buf,
        0,
        0,
        sq,
        SpaceIdentityMarkStyle::Color,
        false,
        &dark,
    );
    assert_eq!(
        (
            color_buf[(0, 0)].symbol(),
            color_buf[(0, 0)].fg,
            color_buf[(0, 0)].bg
        ),
        ("▪", dark.green, dark.surface0)
    );
    render_space_mark_cell(
        &mut color_buf,
        1,
        0,
        sq,
        SpaceIdentityMarkStyle::Color,
        true,
        &dark,
    );
    assert_eq!(
        (
            color_buf[(1, 0)].symbol(),
            color_buf[(1, 0)].fg,
            color_buf[(1, 0)].bg
        ),
        ("▪", dark.overlay0, dark.surface0)
    );
    assert!(color_buf[(1, 0)].modifier.contains(Modifier::DIM));

    let mut custom = dark.clone();
    custom.panel_bg = mark.color;
    custom.overlay0 = mark.color;
    let mut custom_buf = Buffer::empty(Rect::new(0, 0, 4, 1));
    render_space_mark_cell(
        &mut custom_buf,
        0,
        0,
        mark,
        SpaceIdentityMarkStyle::Letter,
        false,
        &custom,
    );
    assert_eq!(
        (custom_buf[(0, 0)].fg, custom_buf[(0, 0)].bg),
        (mark.color, Color::Reset)
    );
    assert!(
        custom_buf[(0, 0)]
            .modifier
            .contains(Modifier::BOLD | Modifier::REVERSED)
    );
    render_space_mark_cell(
        &mut custom_buf,
        1,
        0,
        mark,
        SpaceIdentityMarkStyle::Letter,
        true,
        &custom,
    );
    assert!(
        custom_buf[(1, 0)]
            .modifier
            .contains(Modifier::BOLD | Modifier::REVERSED | Modifier::DIM)
    );
    render_space_mark_cell(
        &mut custom_buf,
        2,
        0,
        SpaceMark {
            glyph: 'A',
            color: Color::Reset,
        },
        SpaceIdentityMarkStyle::Letter,
        false,
        &dark,
    );
    assert_eq!(
        (custom_buf[(2, 0)].fg, custom_buf[(2, 0)].bg),
        (Color::Reset, Color::Reset)
    );
    render_space_mark_cell(
        &mut custom_buf,
        99,
        99,
        mark,
        SpaceIdentityMarkStyle::Letter,
        false,
        &dark,
    );
}
