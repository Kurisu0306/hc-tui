//! Docker exec endpoint parsing, allowlist validation, and argv tests.

use hc_proto::endpoint::{Docker, Endpoint, Env, Platform, docker, remote, resolve};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct NoPlatform;

impl Platform for NoPlatform {
    fn run_user_dir(&self) -> Option<PathBuf> {
        None
    }

    fn read_file(&self, _path: &Path) -> io::Result<String> {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }
}

fn mk_env(pairs: &[(&str, &str)]) -> Env {
    pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

#[test]
fn resolves_docker_container_without_user() {
    let env = mk_env(&[]);
    let endpoint = resolve(&env, None, Some("docker://dev-box"), &NoPlatform).unwrap();
    let Endpoint::Docker(d) = &endpoint else {
        panic!("expected docker endpoint, got {endpoint:?}");
    };
    assert_eq!(
        d,
        &Docker {
            container: "dev-box".into(),
            user: None,
            session: "default".into(),
            context: Some("default".into()),
        }
    );
    assert_eq!(d.display_target(), "docker://dev-box");
    assert!(endpoint.is_remote());
    assert_eq!(
        endpoint.remote_target().as_deref(),
        Some("docker://dev-box")
    );
    assert_eq!(endpoint.diag_transport(), "docker");
    let raw_argv = d.argv();
    let argv: Vec<&OsStr> = raw_argv.iter().map(OsString::as_os_str).collect();
    assert_eq!(
        argv,
        [
            OsStr::new("--context=default"),
            OsStr::new("exec"),
            OsStr::new("-i"),
            OsStr::new("dev-box"),
            OsStr::new("hc"),
            OsStr::new("connect"),
            OsStr::new("--session=default"),
        ]
    );
}

#[test]
fn resolves_docker_container_with_user_and_uid_gid() {
    let env = mk_env(&[]);
    let endpoint = resolve(
        &env,
        Some(OsStr::new("work")),
        Some("docker://alice@dev-box"),
        &NoPlatform,
    )
    .unwrap();
    let Endpoint::Docker(d) = endpoint else {
        panic!("expected docker endpoint");
    };
    assert_eq!(d.user.as_deref(), Some("alice"));
    assert_eq!(d.container, "dev-box");
    assert_eq!(d.session, "work");
    assert_eq!(d.display_target(), "docker://alice@dev-box");

    let uid_gid = docker("docker://1000:1000@dev-box", "default").unwrap();
    assert_eq!(uid_gid.user.as_deref(), Some("1000:1000"));
    assert_eq!(uid_gid.container, "dev-box");
    assert_eq!(uid_gid.display_target(), "docker://1000:1000@dev-box");

    let underscore_user = docker("docker://_svc.user-1@0123abcd_ef.1-2", "default").unwrap();
    assert_eq!(underscore_user.user.as_deref(), Some("_svc.user-1"));
    assert_eq!(underscore_user.container, "0123abcd_ef.1-2");
}

#[test]
fn docker_argv_passes_session_directly_without_shell_quoting() {
    for session in ["my work", "o'clock", "a$(id)", "-work", "--help"] {
        let d = docker("docker://alice@dev-box", session).unwrap();
        let argv: Vec<String> = d
            .argv()
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            argv,
            [
                "exec",
                "-i",
                "-u",
                "alice",
                "dev-box",
                "hc",
                "connect",
                &format!("--session={session}"),
            ]
        );
    }
}

#[test]
fn docker_ignores_local_socket_rules_while_honoring_session() {
    let env = mk_env(&[
        ("HC_SOCKET", "/tmp/ignored.sock"),
        ("XDG_RUNTIME_DIR", "/tmp/ignored-runtime"),
        ("HC_SESSION", "env-work"),
    ]);
    let Endpoint::Docker(from_env) =
        resolve(&env, None, Some("docker://dev-box"), &NoPlatform).unwrap()
    else {
        panic!("expected docker endpoint");
    };
    assert_eq!(from_env.session, "env-work");

    let Endpoint::Docker(from_arg) = resolve(
        &env,
        Some(OsStr::new("cli-work")),
        Some("docker://dev-box"),
        &NoPlatform,
    )
    .unwrap() else {
        panic!("expected docker endpoint");
    };
    assert_eq!(from_arg.session, "cli-work");
}

#[test]
fn non_docker_targets_continue_resolving_as_ssh() {
    let env: Env = BTreeMap::new();
    for target in ["dev-box", "ssh://alice@host-b:2222", "alice@host-b"] {
        let ep = resolve(&env, None, Some(target), &NoPlatform).unwrap();
        assert!(matches!(ep, Endpoint::Remote(_)), "{target:?} -> {ep:?}");
        assert_eq!(ep.diag_transport(), "remote");
        assert_eq!(ep.remote_target().as_deref(), Some(target));
    }
    assert_eq!(remote("dev-box", "default").unwrap().target, "dev-box");
}

#[test]
fn rejects_unsafe_or_malformed_docker_targets() {
    let env = mk_env(&[]);
    for bad in [
        "docker://",
        "docker://alice@",
        "docker://@dev-box",
        "docker://dev:box",
        "docker://alice@bob@dev-box",
        "docker://my/dev-box",
        "docker://--privileged",
        "docker://-dev-box",
        "docker://-u@dev-box",
        "docker://_dev-box",
        "docker://.dev-box",
        "docker://1000:@dev-box",
        "docker://:1000@dev-box",
        "docker://1:2:3@dev-box",
        "docker://dev box",
        "docker://alice @dev-box",
        "docker://dev\tbox",
        "docker://dev\nbox",
        "docker://dev\x00box",
    ] {
        let err = resolve(&env, None, Some(bad), &NoPlatform).unwrap_err();
        assert_eq!(err.kind(), Some("usage"), "{bad:?} -> {err}");
        assert!(
            !err.hint().unwrap_or_default().is_empty(),
            "{bad:?} should provide a hint"
        );
    }
    assert_eq!(
        docker("dev-box", "default").unwrap_err().kind(),
        Some("usage")
    );
}
