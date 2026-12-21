use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
use togle_session::Provider;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Binding {
    pub provider: Provider,
    pub id: String,
    home: PathBuf,
    generation: String,
    settings: Vec<Option<FileStamp>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    bytes: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
}

impl Binding {
    pub fn record(provider: Provider, id: &str, home: &Path) -> Result<Self> {
        let marker = home.join("togle-acp-generation");
        if !marker.try_exists()? {
            write_generation(home, false)?;
        }
        Self::read(provider, id, home)
    }

    pub fn check(&self) -> Result<()> {
        crate::local::profile(self.provider, &self.id)?;
        let home = crate::local::home(self.provider, &self.id)?;
        ensure!(
            Self::read(self.provider, &self.id, &home)? == *self,
            "The original profile setup changed. The saved Chat is still available."
        );
        Ok(())
    }

    fn read(provider: Provider, id: &str, home: &Path) -> Result<Self> {
        let paths: &[&str] = match provider {
            Provider::Claude => &[".credentials.json", "settings.json"],
            Provider::Hermes => &["auth.json", "config.yaml", ".env"],
            Provider::Codex => anyhow::bail!("Codex uses its own resume account check"),
        };
        let marker = fs::File::open(home.join("togle-acp-generation"))
            .context("The original profile setup record is unavailable")?;
        let mut generation = String::new();
        marker.take(33).read_to_string(&mut generation)?;
        ensure!(
            generation.len() == 32 && generation.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "This agent profile has an invalid setup record"
        );
        let settings = paths
            .iter()
            .map(|name| stamp(&home.join(name)))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            provider,
            id: id.to_owned(),
            home: home.canonicalize()?,
            generation,
            settings,
        })
    }
}

pub(crate) fn replace_generation(home: &Path) -> Result<()> {
    write_generation(home, true)
}

fn write_generation(home: &Path, replace: bool) -> Result<()> {
    let mut random = [0; 16];
    getrandom::fill(&mut random)
        .map_err(|_| anyhow::anyhow!("Could not record the profile setup"))?;
    let mut file = tempfile::NamedTempFile::new_in(home)?;
    for byte in random {
        write!(file, "{byte:02x}")?;
    }
    file.as_file().sync_all()?;
    let destination = home.join("togle-acp-generation");
    if replace {
        file.persist(destination)?;
    } else if let Err(error) = file.persist_noclobber(destination)
        && error.error.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(error.into());
    }
    Ok(())
}

fn stamp(path: &Path) -> Result<Option<FileStamp>> {
    let data = match fs::metadata(path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Could not inspect the original profile settings"),
    };
    ensure!(data.is_file(), "An agent profile setting is not a file");
    Ok(Some(FileStamp {
        bytes: data.len(),
        modified: data.modified()?,
        created: data.created().ok(),
    }))
}
