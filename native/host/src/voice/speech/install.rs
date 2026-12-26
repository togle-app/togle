//! Brings speech recognition to this computer: the engine, and the models
//! that a language needs. It starts only when someone asks for it. Nothing
//! is used before its checksum fits, and a download that was cut short goes
//! on where it was.
use super::catalog::{self, Build, Model, Record};
use super::{Ears, Local};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use togle_session::InstallProgress;
use togle_session::voice::SpeechState;

/// The servers slow a long transfer down, so a file comes in short parts over
/// a few connections.
const CONNECTIONS: usize = 4;
const PART: u64 = if cfg!(test) { 1_000 } else { 16 * 1024 * 1024 };
/// A part is asked for this often in a row without a single new byte.
const ATTEMPTS: u32 = 6;

const STOPPED: &str = "The download was stopped";
const UNREACHABLE: &str = "The download broke off. Check the connection and try again.";
const DAMAGED: &str = "The download arrived damaged. Try again.";
const NO_BUILD: &str = "Speech recognition has no build for this computer.";

/// What work in the background needs of the speech recognition here.
pub trait Engine: Send + Sync {
    /// What a language still needs on this computer. None when it is there.
    fn lacks(&self, language: &str) -> Option<SpeechState>;
    /// Opens recognizers that give way to everything else. They are not the
    /// ones of dictation, so nobody who speaks waits in line behind them.
    fn open(&self) -> Result<Arc<dyn Ears>>;
    /// Brings what a language needs to this computer.
    fn install(&self, language: &str) -> Result<Install>;
}

/// The files on this computer, and the program that runs them.
pub struct Files {
    pub program: PathBuf,
    pub home: Option<PathBuf>,
}

impl Engine for Files {
    fn lacks(&self, language: &str) -> Option<SpeechState> {
        let Some(home) = &self.home else {
            return Some(catalog::missing(language));
        };
        if catalog::installed(home).is_some_and(|installed| installed.hears(language)) {
            return None;
        }
        Some(match wanted(home, language) {
            Ok(pieces) => missing(&pieces),
            Err(error) => SpeechState::Failed(error.to_string()),
        })
    }

    fn open(&self) -> Result<Arc<dyn Ears>> {
        let installed = self.home.as_deref().and_then(catalog::installed);
        let installed = installed.context(super::super::offline::MISSING)?;
        Ok(Arc::new(Local::open(&self.program, &installed, true)?))
    }

    fn install(&self, language: &str) -> Result<Install> {
        let home = self.home.clone().context("Togle has no folder for it")?;
        let pieces = wanted(&home, language)?;
        Install::start(home, pieces, Arc::new(Web::default()))
    }
}

/// One file to fetch.
pub struct Piece {
    url: String,
    bytes: u64,
    sha256: String,
    part: Part,
}

enum Part {
    /// The archive of this build.
    Engine(&'static Build),
    Model(&'static Model),
}

impl Piece {
    fn engine(build: &'static Build) -> Self {
        Self {
            url: build.url(),
            bytes: build.bytes,
            sha256: build.sha256.into(),
            part: Part::Engine(build),
        }
    }

    fn model(model: &'static Model) -> Self {
        Self {
            url: model.url(),
            bytes: model.bytes,
            sha256: model.sha256.into(),
            part: Part::Model(model),
        }
    }
}

/// What this language still needs in `home`, the engine first.
pub fn wanted(home: &Path, language: &str) -> Result<Vec<Piece>> {
    let there = Record::read(home).filter(|(record, build)| build.lies_in(&home.join(&record.dir)));
    let build = match &there {
        Some((_, build)) => build,
        None => catalog::build_here().context(NO_BUILD)?,
    };
    let has = |model: &Model| {
        let listed = |(record, _): &(Record, _)| record.models.iter().any(|id| id == model.id);
        there.as_ref().is_some_and(listed) && size(&model.path(home)) == Some(model.bytes)
    };
    let models = catalog::models_for(language, build.gpu).into_iter();
    let models = models.filter(|model| !has(model)).map(Piece::model);
    let engine = there.is_none().then(|| Piece::engine(build));
    Ok(engine.into_iter().chain(models).collect())
}

/// The names of the models and what all of it weighs.
pub fn missing(pieces: &[Piece]) -> SpeechState {
    let names = pieces.iter().filter_map(|piece| match piece.part {
        Part::Engine(_) => None,
        Part::Model(model) => Some(model.name.to_owned()),
    });
    SpeechState::Missing {
        what: names.collect(),
        bytes: pieces.iter().map(|piece| piece.bytes).sum(),
    }
}

fn size(path: &Path) -> Option<u64> {
    Some(fs::metadata(path).ok()?.len())
}

/// Where the files come from.
pub trait Source: Send + Sync {
    /// The bytes of a file from `from` up to `to`, without that one.
    fn open(&self, url: &str, from: u64, to: u64) -> Result<Box<dyn Read>>;
}

pub struct Web(ureq::Agent);

impl Default for Web {
    fn default() -> Self {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        // Both servers send on to the one that has the file.
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .max_redirects(5)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build();
        Self(agent.new_agent())
    }
}

impl Source for Web {
    fn open(&self, url: &str, from: u64, to: u64) -> Result<Box<dyn Read>> {
        let response = self
            .0
            .get(url)
            .header("Accept-Encoding", "identity")
            .header("Range", format!("bytes={from}-{}", to - 1))
            .call()?;
        let range = response.headers().get("content-range");
        let range = range.and_then(|range| range.to_str().ok());
        ensure!(
            response.status() == ureq::http::StatusCode::PARTIAL_CONTENT
                && range.is_some_and(|range| range.starts_with(&format!("bytes {from}-"))),
            "The server sent another part"
        );
        Ok(Box::new(response.into_body().into_reader()))
    }
}

struct Shared {
    received: AtomicU64,
    total: u64,
    stop: AtomicBool,
}

impl Shared {
    fn go_on(&self) -> Result<()> {
        ensure!(!self.stop.load(Ordering::Acquire), STOPPED);
        Ok(())
    }
}

/// A download that runs. It stops when nobody holds it any more.
pub struct Install {
    shared: Arc<Shared>,
    result: Receiver<Result<()>>,
}

impl Drop for Install {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

impl Install {
    pub fn start(home: PathBuf, pieces: Vec<Piece>, source: Arc<dyn Source>) -> Result<Self> {
        let shared = Arc::new(Shared {
            received: AtomicU64::new(0),
            total: pieces.iter().map(|piece| piece.bytes).sum(),
            stop: AtomicBool::new(false),
        });
        let (send, result) = mpsc::sync_channel(1);
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("togle-speech-download".into())
            .spawn(move || {
                // One that was stopped may still write to the same files.
                static ONE: Mutex<()> = Mutex::new(());
                let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
                let result = install(&home, &pieces, source.as_ref(), &worker);
                let _ = send.send(result.map_err(|error| words(error, worker.total)));
            })?;
        Ok(Self { shared, result })
    }

    /// A download that a test ends itself.
    #[cfg(test)]
    pub fn made_up(received: u64, total: u64) -> (Self, mpsc::SyncSender<Result<()>>) {
        let shared = Arc::new(Shared {
            received: AtomicU64::new(received),
            total,
            stop: AtomicBool::new(false),
        });
        let (send, result) = mpsc::sync_channel(1);
        (Self { shared, result }, send)
    }

    pub fn progress(&self) -> InstallProgress {
        InstallProgress {
            received: self.shared.received.load(Ordering::Acquire),
            total: Some(self.shared.total),
        }
    }

    /// None while it runs.
    pub fn finished(&self) -> Option<Result<()>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!(UNREACHABLE))),
        }
    }
}

/// What went wrong, for the person who waits for it.
fn words(error: anyhow::Error, total: u64) -> anyhow::Error {
    let full = error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == ErrorKind::StorageFull)
    });
    if full {
        let gigabytes = total as f64 / 1e9;
        return anyhow::anyhow!(
            "This computer is low on free space. Speech recognition needs {gigabytes:.1} GB."
        );
    }
    error
}

fn install(home: &Path, pieces: &[Piece], source: &dyn Source, shared: &Shared) -> Result<()> {
    fs::create_dir_all(home.join("models"))?;
    fs::create_dir_all(home.join("downloads"))?;
    for piece in pieces {
        match piece.part {
            Part::Engine(build) => {
                let archive = home.join("downloads").join(build.archive);
                fetch(piece, &archive, source, shared)?;
                let dir = unpack(home, build, &archive)?;
                save(
                    home,
                    &Record {
                        release: catalog::RELEASE.into(),
                        engine: build.id.into(),
                        dir,
                        models: Vec::new(),
                    },
                )?;
                let _ = fs::remove_file(archive);
            }
            Part::Model(model) => {
                fetch(piece, &model.path(home), source, shared)?;
                let (mut record, _) = Record::read(home).context(NO_BUILD)?;
                if !record.models.iter().any(|id| id == model.id) {
                    record.models.push(model.id.into());
                }
                save(home, &record)?;
            }
        }
    }
    Ok(())
}

/// Written after each file, so what is there already never comes again.
fn save(home: &Path, record: &Record) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(home)?;
    file.write_all(&serde_json::to_vec_pretty(record)?)?;
    file.as_file().sync_all()?;
    file.persist(Record::path(home))?;
    Ok(())
}

fn fetch(piece: &Piece, to: &Path, source: &dyn Source, shared: &Shared) -> Result<()> {
    let before = shared.received.load(Ordering::Acquire);
    let fits = |path: &Path| -> Result<bool> {
        Ok(size(path) == Some(piece.bytes) && checksum(path, shared)? == piece.sha256)
    };
    if !fits(to)? {
        let name = to.file_name().context("The download has no name")?;
        let name = name.to_string_lossy();
        let part = to.with_file_name(format!("{name}.part"));
        let list = to.with_file_name(format!("{name}.done"));
        parts(piece, &part, &list, source, shared)?;
        let good = fits(&part)?;
        if good {
            fs::rename(&part, to)?;
        } else {
            let _ = fs::remove_file(&part);
        }
        let _ = fs::remove_file(&list);
        ensure!(good, DAMAGED);
    }
    shared
        .received
        .store(before + piece.bytes, Ordering::Release);
    Ok(())
}

fn checksum(path: &Path, shared: &Shared) -> Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        shared.go_on()?;
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let sum = digest.finalize();
    Ok(sum.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Fetches what `part` does not have yet. `list` says which parts it has.
fn parts(
    piece: &Piece,
    part: &Path,
    list: &Path,
    source: &dyn Source,
    shared: &Shared,
) -> Result<()> {
    let count = piece.bytes.div_ceil(PART);
    let known = || serde_json::from_slice::<BTreeSet<u64>>(&fs::read(list).ok()?).ok();
    let done = Some(part)
        .filter(|part| size(part) == Some(piece.bytes))
        .and_then(|_| known())
        .unwrap_or_default();
    // A full disk says so before anything is fetched.
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(part)?;
    file.set_len(piece.bytes)?;
    drop(file);
    let range = |at: u64| (at * PART, ((at + 1) * PART).min(piece.bytes));
    let had: u64 = done
        .iter()
        .map(|at| range(*at))
        .map(|(from, to)| to.saturating_sub(from))
        .sum();
    shared.received.fetch_add(had, Ordering::AcqRel);
    let left = Mutex::new(
        (0..count)
            .filter(|at| !done.contains(at))
            .collect::<Vec<_>>(),
    );
    left.lock().unwrap().reverse();
    let done = Mutex::new(done);
    let problem = Mutex::new(None);
    let work = || -> Result<()> {
        let mut file = OpenOptions::new().write(true).open(part)?;
        loop {
            let failed = problem.lock().unwrap().is_some();
            let Some(at) = left.lock().unwrap().pop().filter(|_| !failed) else {
                return Ok(());
            };
            one_part(piece, range(at), &mut file, source, shared)?;
            let mut done = done.lock().unwrap();
            done.insert(at);
            // Without it only these bytes come once more.
            let _ = fs::write(list, serde_json::to_vec(&*done)?);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..CONNECTIONS {
            scope.spawn(|| {
                if let Err(error) = work() {
                    problem.lock().unwrap().get_or_insert(error);
                }
            });
        }
    });
    match problem.into_inner().unwrap() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn one_part(
    piece: &Piece,
    (mut from, to): (u64, u64),
    file: &mut File,
    source: &dyn Source,
    shared: &Shared,
) -> Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    let mut attempt = 0;
    while from < to {
        shared.go_on()?;
        if attempt == ATTEMPTS {
            bail!(UNREACHABLE);
        }
        if attempt > 0 && !cfg!(test) {
            std::thread::sleep(Duration::from_secs(1 << (attempt - 1)));
        }
        attempt += 1;
        let Ok(mut body) = source.open(&piece.url, from, to) else {
            continue;
        };
        file.seek(SeekFrom::Start(from))?;
        while from < to {
            shared.go_on()?;
            let most = buffer.len().min(usize::try_from(to - from)?);
            let count = match body.read(&mut buffer[..most]) {
                Ok(0) | Err(_) => break,
                Ok(count) => count,
            };
            file.write_all(&buffer[..count])?;
            from += count as u64;
            shared.received.fetch_add(count as u64, Ordering::AcqRel);
            attempt = 0;
        }
    }
    file.sync_data()?;
    Ok(())
}

/// Unpacks the engine beside what is there. An engine that runs keeps its
/// own folder. Answers with the name of the new one.
fn unpack(home: &Path, build: &Build, archive: &Path) -> Result<String> {
    let stage = tempfile::Builder::new()
        .prefix(".unpack-")
        .tempdir_in(home)?;
    // It reads zip files too on Windows and on macOS.
    let program = if cfg!(windows) {
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(system).join("System32").join("tar.exe")
    } else {
        PathBuf::from("tar")
    };
    let mut command = Command::new(program);
    command
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(stage.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let good = command.status().is_ok_and(|status| status.success());
    ensure!(
        good && build.lies_in(stage.path()),
        "Speech recognition could not be unpacked. Try again."
    );
    let name = format!("engine-{}-{}", catalog::RELEASE, build.id);
    let names = std::iter::once(name.clone()).chain((2..).map(|at| format!("{name}-{at}")));
    for name in names {
        let folder = home.join(&name);
        if folder.symlink_metadata().is_err() {
            fs::rename(stage.path(), folder)?;
            // Its folder is another one now.
            let _ = stage.keep();
            return Ok(name);
        }
    }
    unreachable!("the names never end")
}

#[cfg(test)]
mod tests;
