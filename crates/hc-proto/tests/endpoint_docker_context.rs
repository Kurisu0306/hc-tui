//! Docker context pinning at endpoint resolution.

use hc_proto::endpoint::{
    Endpoint, Env, Platform, docker, docker_context, is_valid_context, resolve,
};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

/// A platform holding one config file at a fixed path.
struct Files(Vec<(PathBuf, String)>);

impl Platform for Files {
    fn run_user_dir(&self) -> Option<PathBuf> {
        None
    }

    fn read_file(&self, path: &Path) -> io::Result<String> {
        self.0
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, text)| text.clone())
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }
}

fn env(pairs: &[(&str, &str)]) -> Env {
    pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

fn config(path: &str, text: &str) -> Files {
    Files(vec![(PathBuf::from(path), text.into())])
}

fn pinned(env: &Env, platform: &Files) -> Option<String> {
    docker_context(env, platform).unwrap()
}

#[test]
fn context_names_follow_the_docker_rule() {
    for ok in ["staging", "a.b+c_d-e", "default", "0x"] {
        assert!(is_valid_context(ok), "{ok}");
    }
    for bad in ["-bad", "a b", "", "a/b", "--help", "é"] {
        assert!(!is_valid_context(bad), "{bad:?}");
    }
}

#[test]
fn context_from_the_environment_wins_over_the_config_file() {
    let files = config(
        "/home/user/.docker/config.json",
        r#"{"currentContext":"prod"}"#,
    );
    let e = env(&[("DOCKER_CONTEXT", "staging"), ("HOME", "/home/user")]);
    assert_eq!(pinned(&e, &files).as_deref(), Some("staging"));
}

#[test]
fn context_from_docker_config_dir_or_home() {
    let json = r#"{"auths":{},"currentContext":"staging"}"#;
    let via_config = env(&[("DOCKER_CONFIG", "/etc/dk"), ("HOME", "/home/user")]);
    let files = config("/etc/dk/config.json", json);
    assert_eq!(pinned(&via_config, &files).as_deref(), Some("staging"));

    let via_home = env(&[("HOME", "/home/user")]);
    let files = config("/home/user/.docker/config.json", json);
    assert_eq!(pinned(&via_home, &files).as_deref(), Some("staging"));

    // An empty DOCKER_CONFIG falls back to $HOME/.docker.
    let empty = env(&[("DOCKER_CONFIG", ""), ("HOME", "/home/user")]);
    assert_eq!(pinned(&empty, &files).as_deref(), Some("staging"));
}

#[test]
fn unusable_config_falls_back_to_default() {
    let e = env(&[("HOME", "/home/user")]);
    let path = "/home/user/.docker/config.json";
    assert_eq!(pinned(&e, &Files(vec![])).as_deref(), Some("default"));
    for text in [
        "not json",
        "{}",
        r#"{"currentContext":""}"#,
        r#"{"currentContext":3}"#,
    ] {
        assert_eq!(
            pinned(&e, &config(path, text)).as_deref(),
            Some("default"),
            "{text}"
        );
    }
    assert_eq!(
        pinned(&env(&[]), &Files(vec![])).as_deref(),
        Some("default")
    );
}

#[test]
fn docker_host_disables_pinning_only_when_non_empty() {
    let files = Files(vec![]);
    let set = env(&[
        ("DOCKER_HOST", "tcp://host-a:2375"),
        ("DOCKER_CONTEXT", "staging"),
    ]);
    assert_eq!(pinned(&set, &files), None);

    let empty = env(&[("DOCKER_HOST", ""), ("DOCKER_CONTEXT", "staging")]);
    assert_eq!(pinned(&empty, &files).as_deref(), Some("staging"));
}

#[test]
fn malformed_context_is_a_usage_error() {
    for bad in ["-bad", "a b"] {
        let e = env(&[("DOCKER_CONTEXT", bad)]);
        let err = resolve(&e, None, Some("docker://dev-box"), &Files(vec![])).unwrap_err();
        assert_eq!(err.kind(), Some("usage"), "{bad}");
    }
    let bad_file = config(
        "/home/user/.docker/config.json",
        r#"{"currentContext":"-bad"}"#,
    );
    let e = env(&[("HOME", "/home/user")]);
    assert!(resolve(&e, None, Some("docker://dev-box"), &bad_file).is_err());
}

#[test]
fn resolve_pins_the_context_and_argv_puts_it_before_exec() {
    let e = env(&[("DOCKER_CONTEXT", "staging")]);
    let Endpoint::Docker(d) = resolve(
        &e,
        Some(OsStr::new("work")),
        Some("docker://alice@dev-box"),
        &Files(vec![]),
    )
    .unwrap() else {
        panic!("expected docker endpoint");
    };
    assert_eq!(d.context.as_deref(), Some("staging"));
    let argv: Vec<String> = d
        .argv()
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        argv,
        [
            "--context=staging",
            "exec",
            "-i",
            "-u",
            "alice",
            "dev-box",
            "hc",
            "connect",
            "--session=work"
        ]
    );

    let plain = docker("docker://dev-box", "work").unwrap();
    assert_eq!(plain.argv()[0], "exec", "no context, no flag");
}

#[test]
fn prefs_target_separates_contexts_but_keeps_default_and_host_keys() {
    let mut d = docker("docker://dev-box", "work").unwrap();
    let plain = d.prefs_target();
    assert_eq!(plain, "docker://dev-box");

    d.context = Some("default".into());
    assert_eq!(d.prefs_target(), plain);
    d.context = Some("staging".into());
    let staging = d.prefs_target();
    d.context = Some("prod".into());
    assert_ne!(staging, d.prefs_target());
    assert_ne!(staging, plain);
    assert_eq!(
        d.display_target(),
        "docker://dev-box",
        "{{machine}} is unchanged"
    );
}
