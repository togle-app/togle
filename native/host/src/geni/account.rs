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

pub(super) fn read_setting<T: serde::de::DeserializeOwned>(
    path: &std::path::Path,
) -> Result<Option<T>> {
    let file = match std::fs::File::open(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        input => input?,
    };
    anyhow::ensure!(
        file.metadata()?.len() <= 2048,
        "This assistant setting is too large."
    );
    Ok(Some(serde_json::from_reader(file)?))
}

pub(super) fn write_setting(path: &std::path::Path, value: &impl Serialize) -> Result<()> {
    use anyhow::Context;
    let folder = path
        .parent()
        .context("Missing assistant settings directory.")?;
    std::fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer(file.as_file_mut(), value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
