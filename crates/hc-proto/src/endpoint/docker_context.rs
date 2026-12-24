//! The Docker context a `docker://` endpoint pins at resolution.

use super::{Env, Platform, docker::is_valid_context, get};
use crate::jsonrpc::RpcError;
use std::path::PathBuf;

/// The context to pin for a Docker endpoint, in the Docker CLI's order:
/// `None` when `DOCKER_HOST` is non-empty (Docker ignores contexts then),
/// else `DOCKER_CONTEXT` if non-empty, else `currentContext` from
/// `<config dir>/config.json` (`DOCKER_CONFIG`, else `$HOME/.docker`), else
/// `default`. An unreadable or malformed config file means `default`, as in
/// Docker itself. A name that is not a plain identifier is a usage error.
pub fn docker_context(env: &Env, platform: &dyn Platform) -> Result<Option<String>, RpcError> {
    if get(env, "DOCKER_HOST").is_some_and(|host| !host.is_empty()) {
        return Ok(None);
    }
    let name = match get(env, "DOCKER_CONTEXT").filter(|name| !name.is_empty()) {
        Some(name) => name.to_string_lossy().into_owned(),
        None => config_context(env, platform).unwrap_or_else(|| "default".into()),
    };
    if is_valid_context(&name) {
        Ok(Some(name))
    } else {
        Err(RpcError::new(
            -32000,
            "usage",
            format!("bad docker context name {name:?}"),
            "DOCKER_CONTEXT must match [a-zA-Z0-9][a-zA-Z0-9_.+-]*",
        ))
    }
}

/// `currentContext` from the Docker config file, when present and non-empty.
fn config_context(env: &Env, platform: &dyn Platform) -> Option<String> {
    let dir = match get(env, "DOCKER_CONFIG").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(get(env, "HOME")?).join(".docker"),
    };
    let text = platform.read_file(&dir.join("config.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let name = json.get("currentContext")?.as_str()?;
    (!name.is_empty()).then(|| name.to_owned())
}
