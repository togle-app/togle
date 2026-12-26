use crate::{Client, STORE_FORMAT, server};
use anyhow::{Context, Result, bail, ensure};
use interprocess::local_socket::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::os::unix::process::CommandExt;
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::{FileTypeExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use togle_session::{Action, Reply, VERSION};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct HostBundle {
    contents: PathBuf,
    revision: String,
    data: PathBuf,
    #[serde(default)]
    layout: BundleLayout,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
enum BundleLayout {
    #[default]
    MacApp,
    DevCache,
}

impl HostBundle {
    pub fn open(contents: &Path, data: Option<PathBuf>) -> Result<Self> {
        Self::open_at(contents, data, BundleLayout::MacApp)
    }

    pub fn open_dev(releases: &Path, revision: &str, data: Option<PathBuf>) -> Result<Self> {
        ensure!(valid_revision(revision), "Invalid Native Dev host revision");
        let bundle = Self::open_at(&releases.join(revision), data, BundleLayout::DevCache)?;
        ensure!(
            bundle.revision == revision
                && dev_revision(&bundle.helper(), &bundle.library())? == revision,
            "Native Dev host files do not match their cache revision"
        );
        Ok(bundle)
    }

    pub fn stage_dev(
        releases: &Path,
        host: &Path,
        ghostty: &Path,
        data: Option<PathBuf>,
    ) -> Result<Self> {
        let revision = dev_revision(host, ghostty)?;
        fs::create_dir_all(releases)?;
        let destination = releases.join(&revision);
        if !destination.try_exists()? {
            let staging = tempfile::tempdir_in(releases)?;
            let host_copy = staging.path().join("togle-native-host");
            let library_copy = staging.path().join(dev_library_name());
            fs::copy(host, &host_copy)?;
            fs::copy(ghostty, &library_copy)?;
            ensure!(
                dev_revision(&host_copy, &library_copy)? == revision,
                "The build changed while staging. Run the Native Dev launcher again."
            );
            fs::write(staging.path().join("native-revision"), &revision)?;
            // Another launcher may have installed the same immutable build.
            if let Err(error) = fs::rename(staging.path(), &destination)
                && !destination.is_dir()
            {
                return Err(error.into());
            }
        }
        Self::open_dev(releases, &revision, data)
    }

    fn open_at(contents: &Path, data: Option<PathBuf>, layout: BundleLayout) -> Result<Self> {
        let contents = contents
            .canonicalize()
            .context("Could not open the Native Dev bundle")?;
        let marker = match layout {
            BundleLayout::MacApp => "Resources/native-revision",
            BundleLayout::DevCache => "native-revision",
        };
        let revision = fs::read_to_string(contents.join(marker))?.trim().to_owned();
        ensure!(
            valid_revision(&revision),
            "Invalid Native Dev bundle revision"
        );
        let data = data.map_or_else(crate::codex::dev_home, Ok)?;
        ensure!(
            data.is_absolute(),
            "Choose an absolute Native Dev data directory"
        );
        let bundle = Self {
            contents,
            revision,
            data,
            layout,
        };
        ensure!(
            bundle.helper().is_file() && bundle.library().is_file(),
            "The Native Dev host or Ghostty library is missing"
        );
        Ok(bundle)
    }

    fn helper(&self) -> PathBuf {
        self.contents.join(match self.layout {
            BundleLayout::MacApp => "Helpers/togle-native-host",
            BundleLayout::DevCache => "togle-native-host",
        })
    }

    fn library(&self) -> PathBuf {
        match self.layout {
            BundleLayout::MacApp => self.contents.join("Frameworks/libghostty-vt.dylib"),
            BundleLayout::DevCache => self.contents.join(dev_library_name()),
        }
    }

    // A staged update can wait for hours. Recheck the files against the
    // selected revision before using them, including on rollback. Checking
    // at activation avoids hashing both bundles on every busy poll.
    fn verify_for_use(&self) -> Result<()> {
        let data = Some(self.data.clone());
        let current = match self.layout {
            BundleLayout::MacApp => Self::open(&self.contents, data)?,
            BundleLayout::DevCache => {
                let releases = self
                    .contents
                    .parent()
                    .context("Missing Native Dev host cache")?;
                Self::open_dev(releases, &self.revision, data)?
            }
        };
        ensure!(
            current == *self,
            "The Native Dev bundle changed before it could be started"
        );
        Ok(())
    }

    fn previous(&self, revision: &str, saved: Option<&Self>) -> Option<Self> {
        if !valid_revision(revision) {
            return None;
        }
        let data = Some(self.data.clone());
        let bundle = if let Some(saved) = saved.filter(|saved| saved.revision == revision) {
            Self::open_at(&saved.contents, data, saved.layout)
        } else if self.layout == BundleLayout::MacApp {
            let contents = self
                .contents
                .ancestors()
                .nth(3)?
                .join(revision)
                .join("Togle Native Dev.app/Contents");
            Self::open(&contents, data)
        } else {
            Self::open_dev(self.contents.parent()?, revision, data)
        };
        bundle.ok().filter(|bundle| bundle.revision == revision)
    }
}

fn valid_revision(revision: &str) -> bool {
    revision.len() == 64
        && revision
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn dev_library_name() -> String {
    format!("libghostty-vt.{}", std::env::consts::DLL_EXTENSION)
}

fn dev_revision(host: &Path, ghostty: &Path) -> Result<String> {
    let digest = |path: &Path| -> io::Result<_> {
        let mut digest = Sha256::new();
        io::copy(&mut File::open(path)?, &mut digest)?;
        Ok(digest.finalize())
    };
    let mut revision = Sha256::new();
    revision.update(digest(host).with_context(|| format!("Read {}", host.display()))?);
    revision.update(digest(ghostty).with_context(|| format!("Read {}", ghostty.display()))?);
    Ok(format!("{:x}", revision.finalize()))
}

#[derive(Default, Deserialize, Serialize, PartialEq, Eq)]
struct Record {
    current: Option<HostBundle>,
    pending: String,
    pending_data: Option<PathBuf>,
    reason: String,
}

struct RunningHost {
    client: Client,
    revision: String,
    protocol: u16,
    store: u16,
    staged: bool,
}

struct Updater {
    endpoint: PathBuf,
    record: PathBuf,
    gate: PathBuf,
    log: PathBuf,
    cwd: PathBuf,
    candidate: HostBundle,
}

pub struct BundleUpdate {
    pub record: PathBuf,
    pub library: PathBuf,
    worker: Option<(Sender<()>, JoinHandle<()>)>,
}

impl Drop for BundleUpdate {
    fn drop(&mut self) {
        if let Some((stop, worker)) = self.worker.take() {
            let _ = stop.send(());
            let _ = worker.join();
        }
    }
}

pub fn launch_bundle_host(
    candidate: HostBundle,
    endpoint: &Path,
    log: PathBuf,
    cwd: PathBuf,
) -> Result<BundleUpdate> {
    server::check_directory(endpoint, true)?;
    let updater = Updater {
        endpoint: endpoint.to_owned(),
        record: beside(endpoint, ".update.json"),
        gate: beside(endpoint, ".validating"),
        log,
        cwd,
        candidate,
    };
    let record = updater.record.clone();
    let lock = updater.lock()?;
    lock.lock()?;
    let mut pending = updater.read()?;
    let workspace = pending
        .pending_data
        .as_ref()
        .or_else(|| pending.current.as_ref().map(|bundle| &bundle.data));
    if workspace.is_some_and(|path| *path != updater.candidate.data) {
        ensure!(
            updater.probe()?.is_none() && !updater.gate.try_exists()?,
            "This endpoint is already assigned to a different Native Dev workspace"
        );
        pending = Record::default();
    }
    pending.pending = updater.candidate.revision.clone();
    pending.pending_data = Some(updater.candidate.data.clone());
    let waiting = updater.attempt(&mut pending)?;
    let desktop = pending.current.as_ref().unwrap_or(&updater.candidate);
    if desktop.layout == BundleLayout::DevCache && desktop != &updater.candidate {
        // A waiting desktop uses the running host's library from the saved
        // record, which was not checked when the candidate was staged.
        desktop.verify_for_use()?;
    }
    let library = desktop.library();
    drop(lock);
    let worker = if waiting {
        let (stop, quit) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("togle-host-update".into())
            .spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    quit.recv_timeout(Duration::from_secs(1))
                {
                    let Ok(lock) = updater.lock() else { break };
                    match lock.try_lock() {
                        Ok(()) => {}
                        Err(fs::TryLockError::WouldBlock) => continue,
                        Err(_) => break,
                    }
                    let Ok(mut record) = updater.read() else {
                        break;
                    };
                    if record.pending != updater.candidate.revision
                        || record.pending_data.as_ref() != Some(&updater.candidate.data)
                    {
                        break;
                    }
                    if !matches!(updater.attempt(&mut record), Ok(true)) {
                        break;
                    }
                }
            })?;
        Some((stop, thread))
    } else {
        None
    };
    Ok(BundleUpdate {
        record,
        library,
        worker,
    })
}

fn beside(endpoint: &Path, suffix: &str) -> PathBuf {
    let mut path = OsString::from(endpoint.as_os_str());
    path.push(suffix);
    path.into()
}

impl Updater {
    fn lock(&self) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(beside(&self.endpoint, ".update.lock"))
    }

    fn read(&self) -> Result<Record> {
        match fs::read(&self.record) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Record::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn save(&self, record: &Record) -> Result<()> {
        let parent = self
            .record
            .parent()
            .context("Missing host update directory")?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut file, record)?;
        file.flush()?;
        file.persist(&self.record)?;
        Ok(())
    }

    fn attempt(&self, record: &mut Record) -> Result<bool> {
        let saved = self.read()?;
        match self.switch(record) {
            Ok(waiting) => {
                if *record != saved {
                    self.save(record)?;
                }
                Ok(waiting)
            }
            Err(error) => {
                record.pending.clear();
                record.pending_data = None;
                record.reason = error.to_string();
                self.save(record)?;
                if self.probe().ok().flatten().is_some_and(|host| !host.staged) {
                    Ok(false)
                } else {
                    Err(error)
                }
            }
        }
    }

    fn switch(&self, record: &mut Record) -> Result<bool> {
        let mut previous = record.current.clone();
        if let Some(mut host) = self.probe()? {
            ensure!(
                host.store == STORE_FORMAT,
                "Native Dev needs an explicit workspace migration"
            );
            ensure!(
                host.protocol == VERSION,
                "The running host uses a different session protocol"
            );
            if host.revision == self.candidate.revision {
                if host.staged {
                    self.candidate.verify_for_use()?;
                    fs::remove_file(&self.gate)?;
                }
                self.finish(record, self.candidate.clone(), String::new());
                return Ok(false);
            }
            if !host.staged {
                previous = self.candidate.previous(&host.revision, previous.as_ref());
                if previous.is_none() {
                    record.reason = "Waiting for the running host to close. Its bundle is unavailable for rollback.".into();
                    return Ok(true);
                }
                record.current.clone_from(&previous);
            }
            let saved = self.read()?;
            if saved.current != record.current
                || saved.pending != record.pending
                || saved.pending_data != record.pending_data
            {
                self.save(record)?;
            }
            match host.client.call(Action::Shutdown)? {
                Reply::Ok => {}
                Reply::Error(reason) if busy_reason(&reason) => {
                    record.reason = reason;
                    return Ok(true);
                }
                Reply::Error(reason) => bail!("Could not stop Native Dev safely. {reason}"),
                _ => bail!("Native Dev did not confirm shutdown"),
            }
            let deadline = Instant::now() + Duration::from_secs(6);
            while self.connect()?.is_some() {
                ensure!(
                    Instant::now() < deadline,
                    "The previous Native Dev host is still closing"
                );
                thread::sleep(Duration::from_millis(100));
            }
        }
        record.reason = "Checking the staged host".into();
        self.save(record)?;
        File::create(&self.gate)?;
        match self.start(&self.candidate) {
            Ok(()) => {
                fs::remove_file(&self.gate)?;
                self.finish(record, self.candidate.clone(), String::new());
            }
            Err(error) => {
                if let Some(previous) =
                    previous.filter(|old| old.revision != self.candidate.revision)
                {
                    self.start(&previous).with_context(|| {
                        format!("The update failed and the previous host could not reopen. {error}")
                    })?;
                    fs::remove_file(&self.gate)?;
                    self.finish(
                        record,
                        previous,
                        format!("The update failed. The previous host is running. {error}"),
                    );
                } else {
                    fs::remove_file(&self.gate)?;
                    return Err(error);
                }
            }
        }
        Ok(false)
    }

    fn finish(&self, record: &mut Record, current: HostBundle, reason: String) {
        record.current = Some(current);
        record.pending.clear();
        record.pending_data = None;
        record.reason = reason;
    }

    fn connect(&self) -> io::Result<Option<Client>> {
        let client = match Client::connect(&self.endpoint) {
            Ok(client) => client,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::ConnectionRefused | ErrorKind::NotFound
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if let Some(stream) = &client.stream {
            stream.set_recv_timeout(Some(Duration::from_secs(2)))?;
            stream.set_send_timeout(Some(Duration::from_secs(2)))?;
        }
        Ok(Some(client))
    }

    fn probe(&self) -> Result<Option<RunningHost>> {
        let Some(mut client) = self.connect()? else {
            return Ok(None);
        };
        let Reply::HostInfo {
            revision,
            protocol,
            store,
            staged,
            ..
        } = client.call(Action::HostInfo)?
        else {
            bail!("Could not read the running Native Dev host")
        };
        Ok(Some(RunningHost {
            client,
            revision,
            protocol,
            store,
            staged,
        }))
    }

    fn start(&self, bundle: &HostBundle) -> Result<()> {
        bundle.verify_for_use()?;
        ensure!(
            self.connect()?.is_none(),
            "Another Native Dev host is starting"
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        let owner = loop {
            match crate::local::claim_data_at(&bundle.data) {
                Ok(owner) => break owner,
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(75));
                }
                Err(error) => return Err(error.into()),
            }
        };
        ensure!(
            self.connect()?.is_none(),
            "Another Native Dev host is starting"
        );
        match fs::symlink_metadata(&self.endpoint) {
            Ok(metadata) => {
                ensure!(
                    metadata.file_type().is_socket(),
                    "The host endpoint is not a socket"
                );
                fs::remove_file(&self.endpoint)?;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        drop(owner);
        let log = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.log)?;
        let mut command = Command::new(bundle.helper());
        command
            .process_group(0)
            .arg(&self.endpoint)
            .arg("serve")
            .current_dir(&self.cwd)
            .env("TOGLE_GHOSTTY_VT", bundle.library())
            .env("TOGLE_NATIVE_HOST_REVISION", &bundle.revision)
            .env("TOGLE_NATIVE_DEV_DATA", &bundle.data)
            .env("TOGLE_NATIVE_UPDATE_GATE", &self.gate)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        let mut child = command
            .spawn()
            .context("Could not start the bundled Native Dev host")?;
        let verified = (|| -> Result<()> {
            let began = Instant::now();
            let mut said = false;
            loop {
                ensure!(
                    child.try_wait()?.is_none(),
                    "The bundled host stopped before it was ready. See {}",
                    self.log.display()
                );
                if let Ok(Some(host)) = self.probe() {
                    ensure!(
                        host.revision == bundle.revision
                            && host.protocol == VERSION
                            && host.store == STORE_FORMAT
                            && host.staged,
                        "The bundled host did not report the expected revision and workspace format"
                    );
                    return Ok(());
                }
                // The first start of a version copies the data before it
                // answers. That takes as long as the disk needs.
                let copying = crate::earlier_data::copying(&bundle.data);
                if copying && !said && began.elapsed() >= Duration::from_secs(2) {
                    said = true;
                    eprintln!("Togle copies your data before this update. This can take a minute.");
                }
                ensure!(
                    copying || began.elapsed() < Duration::from_secs(120),
                    "The bundled host did not become ready"
                );
                thread::sleep(Duration::from_millis(100));
            }
        })();
        if verified.is_ok() {
            thread::spawn(move || {
                let _ = child.wait();
            });
        } else {
            let _ = child.kill();
            let _ = child.wait();
        }
        verified
    }
}

fn busy_reason(reason: &str) -> bool {
    matches!(
        reason,
        "Host has active sessions"
            | "Device pairing is still in progress"
            | "Codex sign-in is still in progress"
            | "An agent installation is running"
            | "Meeting audio is still in progress"
            | "Paired meeting audio is still in progress"
            | "A call is being written down"
            | "Meeting notes are being written"
            | "A calendar is being changed"
            | "An Inbox agent is still answering"
            | "Geni is still answering"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_and_rollback_dev_bundles_recheck_host_and_library_bytes_before_start() -> Result<()> {
        let root = tempfile::tempdir()?;
        let releases = root.path().join("releases");
        let host = root.path().join("helper");
        let library = root.path().join("library");
        fs::write(&library, b"library")?;
        let stage = |bytes: &[u8]| {
            fs::write(&host, bytes)?;
            HostBundle::stage_dev(&releases, &host, &library, Some(root.path().join("data")))
        };
        let old = stage(b"first host")?;
        let candidate = stage(b"next host")?;
        let rollback = candidate
            .previous(&old.revision, Some(&old))
            .context("Missing rollback fixture")?;
        let updater = Updater {
            endpoint: root.path().join("unused.sock"),
            record: root.path().join("update.json"),
            gate: root.path().join("gate"),
            log: root.path().join("host.log"),
            cwd: root.path().to_owned(),
            candidate,
        };
        for bundle in [&updater.candidate, &rollback] {
            bundle.verify_for_use()?;
            for path in [bundle.helper(), bundle.library()] {
                // Change just one byte, leaving the native-revision marker
                // untouched as it would be while a terminal holds the host.
                let original = fs::read(&path)?;
                let mut changed = original.clone();
                changed[0] ^= 1;
                fs::write(&path, changed)?;
                let error = updater.start(bundle).unwrap_err();
                assert!(
                    error
                        .to_string()
                        .contains("do not match their cache revision")
                );
                assert!(!updater.log.exists());
                fs::write(&path, original)?;
                bundle.verify_for_use()?;
            }
        }
        Ok(())
    }
}
