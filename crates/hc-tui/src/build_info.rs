// Derived from the herdr fork's src/build_info.rs (Apache-2.0).
//! Which build this is: the upstream hc-tui version it is based on, and the
//! fork release that carries this tree's own changes.

/// The hc-tui version this tree is based on.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Tag of the fork release this tree builds, from the checked-in
/// `FORK_VERSION` file. An upstream build has no such identity.
pub fn fork_version() -> Option<&'static str> {
    let tag = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/FORK_VERSION")).trim();
    (!tag.is_empty()).then_some(tag)
}

/// The version as shown to people: the upstream version, then the fork
/// release in parentheses.
pub fn display_version() -> String {
    match fork_version() {
        Some(fork) => format!("{VERSION} ({fork})"),
        None => VERSION.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn display_version_names_the_fork_release_after_the_upstream_version() {
        let fork = super::fork_version().expect("FORK_VERSION names a release");
        assert!(fork.starts_with("fork-"), "{fork}");
        assert_eq!(
            super::display_version(),
            format!("{} ({fork})", super::VERSION)
        );
    }
}
