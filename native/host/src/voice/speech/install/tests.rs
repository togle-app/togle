use super::*;
use std::io::Cursor;
use std::time::Instant;

/// A server that holds files in memory. It can break off or send the wrong
/// bytes. Nothing here reaches the network.
#[derive(Default)]
struct Shelf {
    files: Vec<(String, Vec<u8>)>,
    asked: Mutex<Vec<(String, u64)>>,
    /// Every answer ends after this many bytes.
    most: Option<usize>,
    down: AtomicBool,
}

impl Source for Shelf {
    fn open(&self, url: &str, from: u64, to: u64) -> Result<Box<dyn Read>> {
        self.asked.lock().unwrap().push((url.into(), from));
        ensure!(!self.down.load(Ordering::Acquire), "offline");
        let (_, bytes) = self
            .files
            .iter()
            .find(|(name, _)| name == url)
            .context("404")?;
        let mut part = bytes[from as usize..to as usize].to_vec();
        part.truncate(self.most.unwrap_or(part.len()));
        Ok(Box::new(Cursor::new(part)))
    }
}

fn sum(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes(count: usize, seed: usize) -> Vec<u8> {
    (0..count)
        .map(|at| ((at * 31 + seed) % 251) as u8)
        .collect()
}

/// The pieces of this computer with small made-up files behind them.
fn made_up(home: &Path) -> (Vec<Piece>, Shelf) {
    let build = catalog::build_here().unwrap();
    let there = home.join("source");
    let libraries = there.join(build.folder());
    fs::create_dir_all(&libraries).unwrap();
    for name in build.libraries() {
        fs::write(libraries.join(name), b"library").unwrap();
    }
    let archive = home.join("made-up");
    let packed = Command::new("tar")
        .arg(if build.archive.ends_with("gz") {
            "-czf"
        } else {
            "-cf"
        })
        .arg("made-up")
        .args(["-C", "source", "."])
        .current_dir(home)
        .status()
        .unwrap();
    assert!(packed.success());
    let mut pieces = wanted(&home.join("speech"), "auto").unwrap();
    let mut shelf = Shelf::default();
    for (at, piece) in pieces.iter_mut().enumerate() {
        let body = match piece.part {
            Part::Engine(_) => fs::read(&archive).unwrap(),
            Part::Model(_) => bytes(3_500 + at, at),
        };
        piece.bytes = body.len() as u64;
        piece.sha256 = sum(&body);
        shelf.files.push((piece.url.clone(), body));
    }
    (pieces, shelf)
}

fn end(install: &Install) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(result) = install.finished() {
            return result;
        }
        assert!(Instant::now() < until, "the download never ended");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn an_offer_names_the_models_and_the_whole_size() {
    let home = tempfile::tempdir().unwrap();
    let pieces = wanted(home.path(), "auto").unwrap();
    assert!(matches!(pieces[0].part, Part::Engine(_)));
    let SpeechState::Missing { what, bytes } = missing(&pieces) else {
        panic!("a size");
    };
    assert_eq!(what[0], "Parakeet");
    assert_eq!(bytes, pieces.iter().map(|piece| piece.bytes).sum::<u64>());
    assert_eq!(catalog::missing("auto"), missing(&pieces));
    for piece in &pieces {
        assert!(piece.url.starts_with("https://") && piece.sha256.len() == 64);
    }
}

#[test]
fn files_come_in_parts_and_count_only_when_all_are_there() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let (pieces, mut shelf) = made_up(folder.path());
    // Every connection breaks off after a while.
    shelf.most = Some(700);
    let total: u64 = pieces.iter().map(|piece| piece.bytes).sum();
    let models: Vec<_> = pieces
        .iter()
        .filter_map(|piece| match piece.part {
            Part::Model(model) => Some(model),
            Part::Engine(_) => None,
        })
        .collect();
    let home = folder.path().join("speech");
    let install = Install::start(home.clone(), pieces, Arc::new(shelf))?;
    end(&install)?;
    let progress = install.progress();
    assert_eq!((progress.received, progress.total), (total, Some(total)));
    let (record, build) = Record::read(&home).unwrap();
    assert!(build.lies_in(&home.join(&record.dir)));
    assert_eq!(record.release, catalog::RELEASE);
    let ids: Vec<_> = models.iter().map(|model| model.id).collect();
    assert_eq!(record.models, ids);
    for model in models {
        assert!(model.path(&home).is_file());
    }
    // Nothing is left of the way there.
    assert_eq!(fs::read_dir(home.join("downloads"))?.count(), 0);
    let names = |path: &Path| -> Vec<String> {
        let rows = fs::read_dir(path).unwrap().flatten();
        rows.map(|row| row.file_name().to_string_lossy().into())
            .collect()
    };
    assert!(names(&home).iter().all(|name| !name.starts_with('.')));
    assert!(
        names(&home.join("models"))
            .iter()
            .all(|name| name.ends_with(".bin"))
    );
    Ok(())
}

#[test]
fn a_download_that_broke_off_goes_on_where_it_was() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let (mut pieces, shelf) = made_up(folder.path());
    let home = folder.path().join("speech");
    let model = pieces.pop().unwrap();
    let Part::Model(kind) = model.part else {
        panic!("a model comes last");
    };
    fs::create_dir_all(home.join("models"))?;
    let to = kind.path(&home);
    let shared = |stop| Shared {
        received: AtomicU64::new(0),
        total: model.bytes,
        stop: AtomicBool::new(stop),
    };
    // The first two parts of an earlier try, and what a crash left behind.
    let name = to.file_name().unwrap().to_string_lossy().into_owned();
    let mut half = shelf.files.last().unwrap().1.clone();
    half[2_000..].fill(0);
    fs::write(to.with_file_name(format!("{name}.part")), &half)?;
    fs::write(to.with_file_name(format!("{name}.done")), b"[0,1]")?;

    assert!(fetch(&model, &to, &shelf, &shared(true)).is_err());
    assert!(!to.exists());
    let counted = shared(false);
    fetch(&model, &to, &shelf, &counted)?;
    assert_eq!(sum(&fs::read(&to)?), model.sha256);
    assert_eq!(counted.received.load(Ordering::Acquire), model.bytes);
    let mut from: Vec<_> = shelf
        .asked
        .lock()
        .unwrap()
        .iter()
        .map(|one| one.1)
        .collect();
    from.sort_unstable();
    assert_eq!(from, [2_000, 3_000]);
    // A whole file is never fetched again.
    fetch(&model, &to, &shelf, &shared(false))?;
    assert_eq!(shelf.asked.lock().unwrap().len(), 2);
    Ok(())
}

#[test]
fn a_damaged_file_and_a_lost_connection_leave_nothing_to_run() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let (pieces, mut shelf) = made_up(folder.path());
    let home = folder.path().join("speech");
    for (_, body) in &mut shelf.files {
        body[10] ^= 1;
    }
    let shelf = Arc::new(shelf);
    let install = Install::start(home.clone(), pieces, shelf.clone())?;
    assert_eq!(end(&install).unwrap_err().to_string(), DAMAGED);
    assert!(Record::read(&home).is_none());
    assert_eq!(fs::read_dir(home.join("downloads"))?.count(), 0);

    shelf.down.store(true, Ordering::Release);
    fs::remove_dir_all(folder.path().join("source"))?;
    let (pieces, _) = made_up(folder.path());
    let install = Install::start(home.clone(), pieces, shelf)?;
    assert_eq!(end(&install).unwrap_err().to_string(), UNREACHABLE);
    assert!(Record::read(&home).is_none());
    Ok(())
}

#[test]
fn a_full_disk_is_named_with_the_space_it_needs() {
    let full = anyhow::Error::from(std::io::Error::from(ErrorKind::StorageFull));
    let said = words(full, 1_400_000_000).to_string();
    assert_eq!(
        said,
        "This computer is low on free space. Speech recognition needs 1.4 GB."
    );
    assert_eq!(words(anyhow::anyhow!(DAMAGED), 1).to_string(), DAMAGED);
}
