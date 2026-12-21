use super::{AccountBinding, saved::Checkpoint};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek},
    path::{Path, PathBuf},
};
use togle_session::{Provider, Session};

const ROLLOUT_LIMIT: u64 = 64 * 1024 * 1024;
const HEADER_LIMIT: u64 = 1024 * 1024;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct LegacyResume {
    tag: String,
    filename: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerCopy {
    format: String,
    profile: String,
    thread: String,
    tag: String,
}

#[derive(Deserialize)]
struct RolloutHeader {
    #[serde(rename = "type")]
    kind: String,
    payload: RolloutSession,
}

#[derive(Deserialize)]
struct RolloutSession {
    id: String,
    cwd: PathBuf,
}

#[derive(Serialize)]
pub(crate) struct StageReport {
    session: u64,
    already_staged: bool,
    applied: bool,
}

impl LegacyResume {
    pub(super) fn matches_account(&self, account: &AccountBinding) -> bool {
        if !account.can_resume() {
            return false;
        }
        let (Some(user), Some(workspace)) = (&account.user, &account.workspace) else {
            return false;
        };
        let (user, workspace) = (user.trim(), workspace.trim());
        if !(1..=360).contains(&user.len()) || !(1..=360).contains(&workspace.len()) {
            return false;
        }
        // Older clients put the workspace identifier in either position. An
        // email, plan label or organization ID alone cannot authenticate an owner.
        [(workspace, ""), ("", workspace), (workspace, workspace)]
            .iter()
            .any(|(account, organization)| {
                let tuple = ["togle.signin.v1", "codex", account, user, organization];
                let Ok(encoded) = serde_json::to_vec(&tuple) else {
                    return false;
                };
                let digest = Sha256::digest(encoded);
                format!("{:x}", digest)[..32] == self.tag
            })
    }

    pub(super) fn rollout(&self, root: &Path, session: &Session, thread: &str) -> Result<PathBuf> {
        let path = self.path(root, session, thread)?;
        let mut file = File::open(&path).context("The copied Codex rollout is missing")?;
        read_header(&mut file, thread, &session.folder)?;
        Ok(path)
    }

    fn path(&self, root: &Path, session: &Session, thread: &str) -> Result<PathBuf> {
        let source = session
            .imported
            .as_ref()
            .context("This session has no original Codex profile")?;
        ensure!(
            session.id >= crate::acp::IMPORTED_SESSION_BASE
                && source.provider == Provider::Codex
                && source.thread == thread
                && session.codex_profile.as_ref() == Some(&source.profile)
                && is_profile(&source.profile)
                && is_tag(&self.tag)
                && rollout_name(&self.filename, thread),
            "The copied Codex resume record does not match this conversation"
        );
        Ok(root
            .join("codex")
            .join(&source.profile)
            .join("togle-imports")
            .join(session.id.to_string())
            .join(&self.filename))
    }
}

pub(super) fn install_rollout(
    home: &Path,
    copied: &Path,
    thread: &str,
    folder: &Path,
    already_verified: bool,
) -> Result<PathBuf> {
    let filename = copied
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .context("The copied Codex rollout has an invalid filename")?;
    let date = rollout_date(filename, thread)
        .context("The copied Codex rollout has an invalid filename")?;
    let destination = home
        .join("sessions")
        .join(date.format("%Y").to_string())
        .join(date.format("%m").to_string())
        .join(date.format("%d").to_string())
        .join(filename);
    if !already_verified {
        let mut source = File::open(copied)?;
        read_header(&mut source, thread, folder)?;
        stage_rollout(&mut source, &destination)?;
    }
    let mut installed = File::open(&destination)
        .context("The verified Codex rollout is missing from this profile")?;
    read_header(&mut installed, thread, folder)?;
    Ok(fs::canonicalize(destination)?)
}

pub(crate) fn stage(
    root: &Path,
    id: u64,
    owner: &Path,
    rollout: &Path,
    apply: bool,
) -> Result<StageReport> {
    ensure!(
        owner.is_absolute() && rollout.is_absolute(),
        "Use absolute paths to the copied Codex owner record and rollout"
    );
    let crate::acp::CopiedCodex {
        mut session,
        draft,
        queue,
        images,
        next_image,
    } = crate::acp::copied_codex(root, id)?;
    let source = session
        .imported
        .as_ref()
        .context("Missing conversation source")?;
    let owner = File::open(owner).context("Could not read the copied Codex owner record")?;
    ensure!(
        owner.metadata()?.len() <= 4096,
        "The copied owner record is too large"
    );
    let owner: OwnerCopy = serde_json::from_reader(owner.take(4096))?;
    ensure!(
        owner.format == "togle-legacy-codex-owner-1"
            && owner.thread == source.thread
            && owner.profile == source.profile,
        "The saved owner belongs to a different conversation or profile"
    );
    crate::local::profile(Provider::Codex, &owner.profile)
        .context("Import the original profile name and ID before preparing resume")?;
    session.codex_profile = Some(owner.profile);
    let thread = owner.thread;
    let legacy = LegacyResume {
        tag: owner.tag,
        filename: rollout
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .context("Choose the copied Codex rollout file")?
            .to_owned(),
    };
    let destination = legacy.path(root, &session, &thread)?;
    let mut file = File::open(rollout).context("Could not read the copied Codex rollout")?;
    ensure!(
        file.metadata()?.len() <= ROLLOUT_LIMIT,
        "The copied Codex rollout is too large"
    );
    read_header(&mut file, &thread, &session.folder)?;

    match Checkpoint::read(id) {
        Ok(existing) => {
            ensure!(
                existing.legacy.as_ref() == Some(&legacy)
                    && existing.thread.as_ref() == Some(&thread),
                "This conversation already has a different resume record"
            );
            legacy.rollout(root, &session, &thread)?;
            return Ok(StageReport {
                session: id,
                already_staged: true,
                applied: false,
            });
        }
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::NotFound) => {}
        Err(error) => return Err(error),
    }

    if apply {
        let program = crate::local::executable(Provider::Codex)
            .context("Install Codex on this device first")?;
        stage_rollout(&mut file, &destination)?;
        let mut saved = Checkpoint::new(session, program);
        let mut staged_images = Vec::new();
        for (id, source) in images {
            let file = super::images::stage(&root.join("attachments"), File::open(source)?)?;
            anyhow::ensure!(
                file.path().to_str().is_some(),
                "Choose a Unicode Native Dev data path for image attachments"
            );
            saved.assets.insert(id, file.path().to_path_buf());
            staged_images.push(file.into_temp_path());
        }
        saved.next_image = next_image;
        saved.legacy = Some(legacy);
        saved.thread = Some(thread);
        saved.draft = draft;
        saved.next_message = queue.iter().map(|row| row.id).max().unwrap_or_default();
        saved.unsent = queue;
        saved.create()?;
        for mut image in staged_images {
            image.disable_cleanup(true);
        }
    }
    Ok(StageReport {
        session: id,
        already_staged: false,
        applied: apply,
    })
}

fn read_header(file: &mut File, thread: &str, folder: &Path) -> Result<()> {
    let mut first = String::new();
    BufReader::new((&mut *file).take(HEADER_LIMIT)).read_line(&mut first)?;
    ensure!(
        first.ends_with('\n'),
        "Could not read the copied Codex session header"
    );
    let header: RolloutHeader =
        serde_json::from_str(&first).context("Invalid copied Codex session header")?;
    ensure!(
        header.kind == "session_meta"
            && header.payload.id == thread
            && header.payload.cwd.is_absolute()
            && fs::canonicalize(header.payload.cwd)? == fs::canonicalize(folder)?,
        "The Codex rollout belongs to a different conversation or project"
    );
    file.rewind()?;
    Ok(())
}

fn stage_rollout(file: &mut File, path: &Path) -> Result<()> {
    let directory = path.parent().context("Missing copied rollout directory")?;
    fs::create_dir_all(directory)?;
    let mut candidate = tempfile::NamedTempFile::new_in(directory)?;
    let copied = io::copy(&mut file.take(ROLLOUT_LIMIT + 1), &mut candidate)?;
    ensure!(
        copied <= ROLLOUT_LIMIT,
        "The copied Codex rollout grew during import"
    );
    candidate.as_file().sync_all()?;
    match candidate.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            let mut existing = File::open(path)?.take(ROLLOUT_LIMIT + 1);
            let mut candidate = error.file.reopen()?;
            candidate.rewind()?;
            let mut old_hash = Sha256::new();
            let mut new_hash = Sha256::new();
            ensure!(
                io::copy(&mut existing, &mut old_hash)? == copied
                    && io::copy(&mut candidate, &mut new_hash)? == copied
                    && old_hash.finalize() == new_hash.finalize(),
                "A different copied rollout already exists for this conversation"
            );
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn is_profile(id: &str) -> bool {
    id == "codex"
        || id.strip_prefix("codex-p-").is_some_and(|suffix| {
            suffix.len() == 20
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        })
}

fn is_tag(tag: &str) -> bool {
    tag.len() == 32
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn rollout_name(name: &str, thread: &str) -> bool {
    rollout_date(name, thread).is_some()
}

fn rollout_date(name: &str, thread: &str) -> Option<chrono::NaiveDateTime> {
    if !super::valid_thread_id(thread) {
        return None;
    }
    let date = name
        .strip_prefix("rollout-")?
        .strip_suffix(&format!("-{thread}.jsonl"))?;
    chrono::NaiveDateTime::parse_from_str(date, "%Y-%m-%dT%H-%M-%S").ok()
}
