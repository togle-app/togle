//! A separate, read-only Windows copy. This file is never opened by the Geni
//! service, included in a prompt, or made available over a device connection.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
};
use togle_session::{
    GeniScreen, SecretText,
    geni_history::{Entry, TURN_LIMIT},
};

#[cfg(test)]
mod tests;
mod windows;

const FILE: &str = "earlier-geni.dpapi";
const LIMIT: usize = 1_500_000;
const INVALID: &str = "Could not verify the separate Ask Geni copy.";
type Turn = (Entry, Option<GeniScreen>);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    source: String,
    turns: Vec<Turn>,
    // Neither the review code nor a request to import is part of the file.
    #[serde(default, skip_serializing)]
    review: Option<String>,
}

impl Archive {
    fn parse(text: &str) -> Result<Self> {
        let value: Self = serde_json::from_str(text).map_err(|_| anyhow::anyhow!(INVALID))?;
        let hex = |s: &str, size| s.len() == size && s.bytes().all(|b| b.is_ascii_hexdigit());
        let mut ids = BTreeSet::new();
        ensure!(
            text.len() <= LIMIT
                && hex(&value.source, 64)
                && (1..=TURN_LIMIT).contains(&value.turns.len())
                && value.turns.iter().all(|(turn, link)| {
                    hex(&turn.id, 32)
                        && ids.insert(&turn.id)
                        && turn.at > 0
                        && !turn.question.trim().is_empty()
                        && turn.question.len() <= 16_000
                        && !turn.answer.trim().is_empty()
                        && turn.answer.len() <= 1_000_000
                        && turn.model.as_ref().is_none_or(|model| {
                            !model.trim().is_empty()
                                && model.len() <= 256
                                && !model.chars().any(char::is_control)
                        })
                        && matches!(
                            link,
                            None | Some(
                                GeniScreen::Inbox
                                    | GeniScreen::Meetings
                                    | GeniScreen::Tasks
                                    | GeniScreen::Agents
                            )
                        )
                }),
            INVALID
        );
        Ok(value)
    }
}

struct Store {
    path: PathBuf,
    purpose: [u8; 32],
}

impl Store {
    fn at(root: &Path) -> Result<Self> {
        use std::path::{Component, Prefix};
        let root = root.canonicalize()?;
        ensure!(
            root.is_dir()
                && matches!(root.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))),
            INVALID
        );
        let purpose = Sha256::new()
            .chain_update(b"togle-native-dev/earlier-geni/1")
            .chain_update(root.as_os_str().as_encoded_bytes())
            .finalize()
            .into();
        Ok(Self {
            path: root.join(FILE),
            purpose,
        })
    }

    fn read(&self) -> Result<Option<Archive>> {
        let info = match fs::symlink_metadata(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let limit = (LIMIT + 4096) as u64;
        ensure!(info.is_file() && info.len() <= limit, INVALID);
        let mut sealed = Vec::new();
        fs::File::open(&self.path)?
            .take(limit + 1)
            .read_to_end(&mut sealed)?;
        ensure!(
            !sealed.is_empty() && sealed.len() <= limit as usize,
            INVALID
        );
        let data = windows::convert(&sealed, &self.purpose, false)?;
        let text = SecretText(String::from_utf8(data).map_err(|_| anyhow::anyhow!(INVALID))?);
        let copy = Archive::parse(&text.0)?;
        ensure!(copy.review.is_none(), INVALID);
        Ok(Some(copy))
    }

    fn import(&self, input: &str) -> Result<serde_json::Value> {
        let copy = Archive::parse(input)?;
        let count = copy.turns.len();
        let links = copy.turns.iter().filter(|(_, page)| page.is_some()).count();
        let text = SecretText(serde_json::to_string(&copy)?);
        let review = format!(
            "{:x}",
            Sha256::new()
                .chain_update(self.purpose)
                .chain_update(text.0.as_bytes())
                .finalize()
        );
        ensure!(
            copy.review.as_ref().is_none_or(|code| code == &review),
            INVALID
        );
        let status = if let Some(previous) = self.read()? {
            let saved = SecretText(serde_json::to_string(&previous)?);
            ensure!(
                text.0 == saved.0,
                "An earlier copy already exists on this computer."
            );
            "already_archived"
        } else if copy.review.is_none() {
            return Ok(
                serde_json::json!({"status":"preview","count":count,"links":links,"review":review}),
            );
        } else {
            let sealed = windows::convert(text.0.as_bytes(), &self.purpose, true)?;
            let mut file = tempfile::NamedTempFile::new_in(self.path.parent().context(INVALID)?)?;
            file.write_all(&sealed)?;
            file.as_file().sync_all()?;
            // A second import cannot replace a file that appeared since preview.
            file.persist_noclobber(&self.path)?;
            "archived"
        };
        Ok(serde_json::json!({"status":status,"count":count,"links":links}))
    }
}

fn desktop() -> bool {
    cfg!(debug_assertions) && std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none()
}

/// Read only for the separate Windows desktop page. No account is selected.
pub fn earlier_geni() -> Result<Vec<(Entry, Option<GeniScreen>)>> {
    if !desktop() {
        return Ok(Vec::new());
    }
    let root = crate::dev_home()?;
    if !root.try_exists()? {
        return Ok(Vec::new());
    }
    Ok(Store::at(&root)?
        .read()?
        .map_or_else(Vec::new, |copy| copy.turns))
}

/// Private command of the Windows migration helper, before any IPC setup.
#[doc(hidden)]
pub fn archive_from_stdin() -> Result<()> {
    ensure!(
        desktop() && !io::stdin().is_terminal(),
        "Use the Windows Dev transfer helper."
    );
    let mut input = SecretText(String::new());
    io::stdin()
        .lock()
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut input.0)?;
    ensure!(input.0.len() <= LIMIT, INVALID);
    let report = Store::at(&crate::dev_home()?)?.import(&input.0)?;
    println!("{report}");
    Ok(())
}
