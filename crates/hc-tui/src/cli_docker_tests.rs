//! Docker endpoint tests for `cli` and `cli_endpoint`.
use super::*;
use crate::test_support::TestDir;
use hc_proto::endpoint::{Docker, Remote, docker, remote};

fn env_with(pairs: &[(&str, &str)]) -> Env {
    pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

fn docker_ep(target: &str, session: &str) -> Endpoint {
    Endpoint::Docker(docker(target, session).unwrap())
}

#[test]
fn help_text_documents_docker_remote_transport() {
    let help = help_text();
    assert!(help.contains("docker://[user@]<container>"), "{help}");
    assert!(help.contains("docker exec -i"), "{help}");
}

#[test]
fn caller_never_crosses_a_docker_endpoint() {
    let env = env_with(&[
        ("HC_TERMINAL_ID", "t7"),
        ("HC_TERMINAL_SOCKET", "/run/scratch/hc.sock"),
    ]);
    let ep = docker_ep("docker://alice@dev-box", "scratch");
    assert_eq!(self_caller(&env, &ep), None);
}

#[test]
fn docker_endpoint_gets_shared_attach_and_rpc() {
    let ep = docker_ep("docker://dev-box", "scratch");
    let _ = shared_attach(&ep, &None);
    let _ = shared_rpc(&ep, &None, Arc::default());
}

#[test]
fn docker_preferences_path_never_collides_with_same_named_ssh_host() {
    let state = TestDir::new("hc-tui-docker-prefs");
    let env = env_with(&[("XDG_STATE_HOME", state.to_str().unwrap())]);
    let config = crate::config::Config::default();
    let base_shell = || {
        crate::chrome::ClientShellConfig::from_config(
            &config,
            None,
            None,
            std::path::PathBuf::new(),
        )
    };

    let ssh_ep = Endpoint::Remote(Remote {
        target: "dev-box".into(),
        session: "work".into(),
    });
    let docker_plain = Endpoint::Docker(Docker {
        container: "dev-box".into(),
        user: None,
        session: "work".into(),
        context: None,
    });
    let docker_user = docker_ep("docker://alice@dev-box", "work");

    let ssh_path = apply_endpoint_shell(base_shell(), &ssh_ep, &env)
        .preferences_path
        .expect("ssh preferences path");
    let docker_plain_path = apply_endpoint_shell(base_shell(), &docker_plain, &env)
        .preferences_path
        .expect("docker preferences path");
    let docker_user_path = apply_endpoint_shell(base_shell(), &docker_user, &env)
        .preferences_path
        .expect("docker user preferences path");

    assert_ne!(ssh_path, docker_plain_path);
    assert_ne!(ssh_path, docker_user_path);
    assert_ne!(docker_plain_path, docker_user_path);
    assert_ne!(
        remote("dev-box", "work").unwrap().target,
        docker("docker://dev-box", "work").unwrap().display_target()
    );
}

#[test]
fn docker_preferences_path_separates_contexts_but_keeps_default() {
    let state = TestDir::new("hc-tui-docker-ctx-prefs");
    let env = env_with(&[("XDG_STATE_HOME", state.to_str().unwrap())]);
    let config = crate::config::Config::default();
    let path_for = |context: Option<&str>| {
        let shell = crate::chrome::ClientShellConfig::from_config(
            &config,
            None,
            None,
            std::path::PathBuf::new(),
        );
        let ep = Endpoint::Docker(Docker {
            context: context.map(Into::into),
            ..docker("docker://dev-box", "work").unwrap()
        });
        apply_endpoint_shell(shell, &ep, &env)
            .preferences_path
            .expect("docker preferences path")
    };

    let (staging, prod) = (path_for(Some("staging")), path_for(Some("prod")));
    assert_ne!(staging, prod);
    // The default context and `DOCKER_HOST` (no pin) keep today's key.
    assert_eq!(path_for(Some("default")), path_for(None));
    assert_ne!(staging, path_for(None));
}
