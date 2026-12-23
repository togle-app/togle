use super::base_archive;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use togle_session::{Provider, Session};

const TRANSCRIPT_LIMIT: u64 = 64 * 1024 * 1024;
const OWNER_LIMIT: u64 = 4096;
const STATUS_LIMIT: u64 = 32 * 1024;
const DIRECTORY: &str = "claude-copy-sources";
pub(super) const CHECKPOINTS: &str = "acp-legacy-resumes";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerCopy {
    format: String,
    profile: String,
    thread: String,
    tag: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct Prepared {
    pub profile: String,
    pub thread: String,
    folder: PathBuf,
    tag: String,
    digest: String,
    pub witness: String,
}

pub(super) struct Launch {
    pub copy: Prepared,
    home: PathBuf,
    program: PathBuf,
}

impl Launch {
    pub(super) fn prepare(
        copy: Prepared,
        root: &Path,
        session: &Session,
        account: &crate::local::Account,
        loaded: bool,
    ) -> Result<Self> {
        let program = crate::local::executable(Provider::Claude).context(
            "Install Claude Code on this host before continuing the copied conversation",
        )?;
        let launch = Self {
            copy,
            home: account.home.clone(),
            program,
        };
        launch.verify_account()?;
        // The person's own account has the original conversation already.
        let loaded = loaded || account.found();
        launch.copy.install(root, session, &launch.home, loaded)?;
        Ok(launch)
    }

    pub(super) fn verify_account(&self) -> Result<()> {
        self.copy.verify_account(&self.program, &self.home)
    }
}

#[derive(Serialize)]
pub(crate) struct Report {
    session: u64,
    already_staged: bool,
    applied: bool,
}

pub(crate) fn stage(
    root: &Path,
    id: u64,
    owner: &Path,
    transcript: &Path,
    apply: bool,
) -> Result<Report> {
    ensure!(
        owner.is_absolute() && transcript.is_absolute(),
        "Use absolute paths to the copied Claude owner and transcript"
    );
    let archive = base_archive(root, id)?;
    let owner_file = File::open(owner).context("Could not read the copied Claude owner record")?;
    ensure!(
        owner_file.metadata()?.len() <= OWNER_LIMIT,
        "The copied Claude owner record is too large"
    );
    let owner: OwnerCopy = serde_json::from_reader(owner_file.take(OWNER_LIMIT))?;
    ensure!(
        owner.format == "togle-legacy-claude-owner-1",
        "Choose a Claude Code owner copy"
    );
    let folder = archive
        .session
        .folder
        .canonicalize()
        .context("Open the original project folder before staging this copy")?;
    let mut input = open_transcript(transcript)?;
    let witness = read_transcript(&mut input, &owner.thread, &folder, &archive.messages)?;
    let prepared = Prepared {
        profile: owner.profile,
        thread: owner.thread,
        folder,
        tag: owner.tag,
        digest: digest(&mut input)?,
        witness,
    };
    prepared.check(&archive.session)?;
    crate::local::profile(Provider::Claude, &prepared.profile)
        .context("Import the original Claude profile name and ID before preparing resume")?;
    if let Some(existing) = Prepared::read(root, &archive.session)? {
        ensure!(
            existing == prepared,
            "This conversation already has a different Claude resume record"
        );
        existing.open_staged(root, id)?;
        return Ok(Report {
            session: id,
            already_staged: true,
            applied: false,
        });
    }
    if apply {
        let (record, copied) = paths(root, id);
        fs::create_dir_all(record.parent().context("The copy directory is invalid")?)?;
        persist_copy(&mut input, &copied, &prepared.digest)?;
        let file = tempfile::NamedTempFile::new_in(record.parent().unwrap())?;
        serde_json::to_writer(file.as_file(), &prepared)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(record)?;
    }
    Ok(Report {
        session: id,
        already_staged: false,
        applied: apply,
    })
}

impl Prepared {
    pub(super) fn provider_folder(&self) -> Result<PathBuf> {
        let folder = PathBuf::from(provider_path(&self.folder)?.as_ref());
        ensure!(
            folder.canonicalize()? == self.folder,
            "Claude Code's project directory has changed"
        );
        Ok(folder)
    }

    pub(super) fn read(root: &Path, session: &Session) -> Result<Option<Self>> {
        if !session
            .imported
            .as_ref()
            .is_some_and(|source| source.provider == Provider::Claude)
        {
            return Ok(None);
        }
        let (record, _) = paths(root, session.id);
        let file = match File::open(record) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        ensure!(
            file.metadata()?.len() <= OWNER_LIMIT,
            "The Claude resume record is too large"
        );
        let prepared: Self = serde_json::from_reader(file.take(OWNER_LIMIT))?;
        prepared.check(session)?;
        Ok(Some(prepared))
    }

    fn check(&self, session: &Session) -> Result<()> {
        let source = session
            .imported
            .as_ref()
            .context("This conversation has no copied Claude source")?;
        ensure!(
            (self.profile == "claude"
                || self
                    .profile
                    .strip_prefix("claude-p-")
                    .is_some_and(|id| hex(id, 20)))
                && valid_thread(&self.thread)
                && hex(&self.tag, 32)
                && hex(&self.digest, 64)
                && source.provider == Provider::Claude
                && source.profile == self.profile
                && source.thread == self.thread
                && session.folder.canonicalize()? == self.folder
                && !self.witness.is_empty()
                && self.witness.len() <= 800,
            "The copied Claude resume record does not match this conversation and project"
        );
        Ok(())
    }

    fn open_staged(&self, root: &Path, id: u64) -> Result<File> {
        let (_, transcript) = paths(root, id);
        let mut file = open_transcript(&transcript)?;
        ensure!(
            digest(&mut file)? == self.digest,
            "The staged Claude transcript changed"
        );
        Ok(file)
    }

    fn install(
        &self,
        root: &Path,
        session: &Session,
        home: &Path,
        already_loaded: bool,
    ) -> Result<()> {
        self.check(session)?;
        let mut source = self.open_staged(root, session.id)?;
        let projects = home.join("projects");
        let folder = projects.join(project_bucket(&self.folder)?);
        for directory in [&projects, &folder] {
            match fs::create_dir(directory) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    ensure!(
                        directory.symlink_metadata()?.is_dir(),
                        "The Claude project directory is outside this profile"
                    );
                }
                Err(error) => return Err(error.into()),
            }
        }
        let name = format!("{}.jsonl", self.thread);
        let destination = folder.join(&name);
        let canonical_destination = folder.canonicalize()?;
        for entry in fs::read_dir(&projects)? {
            let other = entry?.path();
            if other.join(&name).try_exists()? && other.canonicalize()? != canonical_destination {
                anyhow::bail!(
                    "This Claude profile already has the conversation in another project"
                );
            }
        }
        if already_loaded {
            // Claude owns this working copy after the first confirmed load and may append to it.
            open_transcript(&destination)?;
        } else {
            persist_copy(&mut source, &destination, &self.digest)?;
        }
        Ok(())
    }

    fn verify_account(&self, program: &Path, home: &Path) -> Result<()> {
        let mut capture = tempfile::tempfile()?;
        let mut command = Command::new(program);
        command
            .args(["auth", "status", "--json"])
            .current_dir(home)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(capture.try_clone()?);
        for (name, value) in crate::local::environment(Some((Provider::Claude, home)))? {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .context("Could not check the selected Claude account")?;
        let deadline = Instant::now() + Duration::from_secs(6);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    anyhow::bail!("Claude Code did not finish checking the selected account");
                }
            }
        };
        ensure!(
            status.success(),
            "Sign in to the original Claude Code account in this profile"
        );
        ensure!(
            capture.metadata()?.len() <= STATUS_LIMIT,
            "Claude Code returned an invalid account status"
        );
        capture.rewind()?;
        let row: Value = serde_json::from_reader(capture.take(STATUS_LIMIT))
            .context("Could not verify the selected Claude account")?;
        let actual_home = row["configDirectory"]
            .as_str()
            .map(Path::new)
            .and_then(|path| path.canonicalize().ok());
        ensure!(
            actual_home == Some(home.canonicalize()?)
                && account_tag(&row).as_deref() == Some(&self.tag),
            "Sign in to the original verified Claude account and organization in this profile"
        );
        Ok(())
    }
}

fn account_tag(row: &Value) -> Option<String> {
    if row["loggedIn"] != true || row["authMethod"] != "claude.ai" {
        return None;
    }
    let organization = first_public_id([
        &row["workspaceId"],
        &row["orgId"],
        &row["organizationId"],
        &row["organization"]["id"],
    ]);
    let account = first_public_id([
        &row["accountId"],
        &row["accountUuid"],
        &row["chatgptAccountId"],
    ]);
    let user = first_public_id([&row["userId"], &row["userUuid"], &row["user"]["id"]]);
    if organization.is_empty() || (account.is_empty() && user.is_empty()) {
        return None;
    }
    let input =
        serde_json::to_vec(&["togle.signin.v1", "claude", account, user, organization]).ok()?;
    Some(format!("{:x}", Sha256::digest(input))[..32].to_owned())
}

fn first_public_id<'a>(values: impl IntoIterator<Item = &'a Value>) -> &'a str {
    values
        .into_iter()
        .filter_map(Value::as_str)
        .filter(|text| text.encode_utf16().count() <= 360)
        .map(str::trim)
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

fn provider_path(folder: &Path) -> Result<Cow<'_, str>> {
    let path = folder
        .to_str()
        .context("Choose a Unicode Claude project path")?;
    #[cfg(windows)]
    if let Some(network) = path.strip_prefix(r"\\?\UNC\") {
        return Ok(Cow::Owned(format!(r"\\{network}")));
    }
    #[cfg(windows)]
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    Ok(Cow::Borrowed(path))
}

pub(super) fn project_bucket(folder: &Path) -> Result<String> {
    let path = provider_path(folder)?;
    let path = path.as_ref();
    #[cfg(target_os = "macos")]
    let normalized: String = unicode_normalization::UnicodeNormalization::nfc(path).collect();
    #[cfg(target_os = "macos")]
    let path = normalized.as_str();
    let mut bucket: String = path
        .encode_utf16()
        .map(|ch| {
            let char = char::from(ch as u8);
            if ch <= 127 && char.is_ascii_alphanumeric() {
                char
            } else {
                '-'
            }
        })
        .collect();
    if bucket.len() > 200 {
        // Claude Code shortens long project directory names with a base-36 suffix.
        let mut code = path
            .encode_utf16()
            .fold(0i32, |value, ch| {
                value.wrapping_mul(31).wrapping_add(i32::from(ch))
            })
            .unsigned_abs();
        let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let mut suffix = Vec::new();
        loop {
            suffix.push(char::from(digits[(code % 36) as usize]));
            code /= 36;
            if code == 0 {
                break;
            }
        }
        bucket.truncate(200);
        bucket.push('-');
        bucket.extend(suffix.into_iter().rev());
    }
    Ok(bucket)
}

fn paths(root: &Path, id: u64) -> (PathBuf, PathBuf) {
    let folder = root.join(DIRECTORY);
    (
        folder.join(format!("{id}.json")),
        folder.join(format!("{id}.jsonl")),
    )
}

pub(super) fn checkpoint(root: &Path, id: u64) -> PathBuf {
    root.join(CHECKPOINTS).join(format!("{id}.json"))
}

fn hex(value: &str, length: usize) -> bool {
    value.len() == length && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn valid_thread(id: &str) -> bool {
    id.len() == 36
        && id.bytes().filter(|&byte| byte == b'-').count() == 4
        && id
            .split('-')
            .zip([8, 4, 4, 4, 12])
            .all(|(part, length)| hex(part, length))
}

fn open_transcript(path: &Path) -> Result<File> {
    let info = path
        .symlink_metadata()
        .context("The copied Claude transcript is missing")?;
    ensure!(
        info.is_file() && info.len() <= TRANSCRIPT_LIMIT,
        "Choose a Claude JSONL transcript up to 64 MB"
    );
    Ok(File::open(path)?)
}

fn read_transcript(
    file: &mut File,
    thread: &str,
    folder: &Path,
    saved: &[togle_session::ChatMessage],
) -> Result<String> {
    ensure!(valid_thread(thread), "Choose a Claude Code conversation ID");
    let mut witness = None;
    for line in BufReader::new((&mut *file).take(TRANSCRIPT_LIMIT + 1)).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let row: Value = serde_json::from_str(&line)
            .context("The copied Claude transcript contains an invalid record")?;
        if row["isSidechain"] == true || !matches!(row["type"].as_str(), Some("user" | "assistant"))
        {
            continue;
        }
        ensure!(
            row["sessionId"] == thread,
            "The copied Claude transcript belongs to another conversation"
        );
        // Claude Code moves to other folders while it works. The message that
        // proves the match was written in the folder of this conversation.
        if row["type"] == "user"
            && row["isMeta"] != true
            && row["cwd"]
                .as_str()
                .and_then(|path| Path::new(path).canonicalize().ok())
                .as_deref()
                == Some(folder)
            && let Some(id) = row["uuid"].as_str()
            && let Some(message) = saved
                .iter()
                .find(|message| message.id == id && message.user && !message.text.trim().is_empty())
        {
            witness = Some(message.text.trim().chars().take(200).collect());
        }
    }
    witness.context("The copied transcript and Chat need a matching user message to verify replay")
}

fn digest(file: &mut File) -> Result<String> {
    file.rewind()?;
    let mut hasher = Sha256::new();
    let copied = std::io::copy(&mut (&mut *file).take(TRANSCRIPT_LIMIT + 1), &mut hasher)?;
    ensure!(
        copied <= TRANSCRIPT_LIMIT,
        "The copied Claude transcript is too large"
    );
    file.rewind()?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn persist_copy(file: &mut File, path: &Path, expected: &str) -> Result<()> {
    // Retain the extended Windows path when publishing the temporary transcript.
    let directory = path
        .parent()
        .context("The Claude project directory is invalid")?
        .canonicalize()?;
    let path = directory.join(
        path.file_name()
            .context("The Claude transcript name is invalid")?,
    );
    if path.try_exists()? {
        ensure!(
            digest(&mut open_transcript(&path)?)? == expected,
            "The target Claude profile already has a different transcript for this conversation"
        );
        return Ok(());
    }
    let mut staged = tempfile::NamedTempFile::new_in(&directory)?;
    file.rewind()?;
    let copied = std::io::copy(&mut file.take(TRANSCRIPT_LIMIT + 1), &mut staged)?;
    ensure!(
        copied <= TRANSCRIPT_LIMIT,
        "The copied Claude transcript is too large"
    );
    staged.flush()?;
    staged.as_file().sync_all()?;
    ensure!(
        digest(staged.as_file_mut())? == expected,
        "The source Claude transcript changed while copying"
    );
    staged.persist_noclobber(path)?;
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn publishes_a_transcript_beyond_the_legacy_windows_path_limit() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("p".repeat(130)).join("t".repeat(130));
        fs::create_dir_all(&directory)?;
        let path = directory.join("copied.jsonl");
        let mut source = tempfile::tempfile()?;
        source.write_all(b"copied transcript\n")?;
        let expected = digest(&mut source)?;

        persist_copy(&mut source, &path, &expected)?;
        assert_eq!(fs::read(path)?, b"copied transcript\n");

        Ok(())
    }
}
