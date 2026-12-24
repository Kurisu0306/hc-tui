//! `hc-tui --skill` prints the installable skill without connecting to anything.

use std::process::Command;

const SKILL: &str = include_str!("../../../skills/hc-tui/SKILL.md");

/// A child with nothing inherited: no `HC_*` endpoint, no real HOME. The
/// manual must print even where no core exists.
fn skill_output(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hc-tui"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/nonexistent")
        .output()
        .unwrap()
}

#[test]
fn skill_prints_the_installable_file_without_a_core() {
    let output = skill_output(&["--skill"]);
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), SKILL);
}

/// The file is a standard skill: front matter with a name and a quoted
/// description under the 1024-character limit, then the manual.
#[test]
fn the_skill_has_standard_front_matter() {
    let mut lines = SKILL.lines();
    assert_eq!(lines.next(), Some("---"));
    assert_eq!(lines.next(), Some("name: hc-tui"));
    let description = lines.next().unwrap().strip_prefix("description: ").unwrap();
    let description = description
        .strip_prefix('"')
        .and_then(|d| d.strip_suffix('"'))
        .expect("quoted YAML description");
    assert!(!description.is_empty() && description.chars().count() < 1024);
    assert_eq!(lines.next(), Some("---"));
}

#[test]
fn the_skill_stays_short_and_points_to_hc() {
    assert!(
        SKILL.lines().count() < 500,
        "skill must stay under 500 lines"
    );
    // Terminal work lives in `hc --skill`; this manual does not copy it.
    assert!(SKILL.contains("hc --skill"));
    // It must name the one command that hangs an agent.
    assert!(SKILL.contains("Bare `hc-tui` takes over the terminal"));
}

#[test]
fn skill_is_listed_in_help() {
    let help = String::from_utf8(skill_output(&["--help"]).stdout).unwrap();
    assert!(help.contains("--skill"));
}
