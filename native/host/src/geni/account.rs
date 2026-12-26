use anyhow::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};
use togle_session::GeniConnection;

pub(crate) fn digest(value: impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)))
}

pub(super) fn profile(root: &std::path::Path, id: &str) -> Result<crate::local::Account> {
    let provider = togle_session::Provider::Codex;
    crate::local::profile_in(root, provider, id)?;
    crate::local::account_in(root, provider, id)
}

/// Whether new questions can go to this profile. Someone can take it off the
/// launchers, and its folder can be gone.
pub(super) fn offered(root: &std::path::Path, id: &str) -> bool {
    let provider = togle_session::Provider::Codex;
    let profile = crate::local::profile_in(root, provider, id);
    profile.is_ok_and(|profile| !crate::local::offers::Offers::new(root).hides(&profile))
}

pub(super) fn account(root: &std::path::Path, connection: &GeniConnection) -> Result<String> {
    // The connection generation still changes on every selection. The
    // storage key survives selecting another profile and coming back.
    if let Some(id) = &connection.profile {
        let generation = crate::cli::assistant_generation(&profile(root, id)?)?;
        digest(("codex", id, generation))
    } else {
        digest(("workspace", &connection.context))
    }
}
