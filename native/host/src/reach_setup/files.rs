//! Files for a terminal on another computer. They go in pieces to the device
//! that runs it, which keeps each upload in a folder of its own and answers
//! with the paths there.
use super::reads::request_id;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const COUNT: usize = 8;
const TOTAL: u64 = 16 * 1024 * 1024;
const PIECE: usize = 96 * 1024;
/// The most uploads that arrive at the same time, and how long one may take.
const UPLOADS: usize = 8;
const LIFETIME: u64 = 10 * 60 * 1000;
const TOO_MUCH: &str = "Attach up to 8 files and 16 MB at a time.";
pub(super) const BROKEN: &str = "The attachment transfer was interrupted. Try again.";
const EXPIRED: &str = "The attachment transfer expired. Try again.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Offer {
    name: String,
    size: u64,
    digest: String,
}

fn digest(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

/// A name that every system can write, 80 letters at most.
fn plain_name(name: &str) -> String {
    let held = |c: char| {
        matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            || c.is_control()
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let clean: String = name
        .chars()
        .map(|c| if held(c) { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    let clean = if clean.is_empty() {
        "Attachment"
    } else {
        clean
    };
    let stem = clean.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_lowercase();
    let numbered = |prefix: &str| {
        let number = stem.strip_prefix(prefix).map(|rest| rest.chars());
        number.is_some_and(|mut rest| {
            rest.next()
                .is_some_and(|c| matches!(c, '1'..='9' | '¹' | '²' | '³'))
                && rest.next().is_none()
        })
    };
    let device = matches!(
        stem.as_str(),
        "con" | "conin$" | "conout$" | "prn" | "aux" | "nul"
    );
    let clean = if device || numbered("com") || numbered("lpt") {
        format!("_{clean}")
    } else {
        clean.to_owned()
    };
    let length = |text: &str| text.encode_utf16().count();
    if length(&clean) <= 80 {
        return clean;
    }
    let kind = clean.rfind('.').map(|at| &clean[at..]).filter(|kind| {
        (2..=11).contains(&kind.len()) && kind[1..].bytes().all(|b| b.is_ascii_alphanumeric())
    });
    let kind = kind.unwrap_or_default();
    let mut short = String::new();
    for letter in clean.chars() {
        if length(&short) + letter.len_utf16() > 80 - kind.len() {
            break;
        }
        short.push(letter);
    }
    format!("{}{kind}", short.trim_end().trim_end_matches('.'))
}

fn offers(value: &Value) -> Result<Vec<Offer>> {
    let offers: Vec<Offer> = serde_json::from_value(value.clone()).context(TOO_MUCH)?;
    let good = |offer: &Offer| {
        let digest = URL_SAFE_NO_PAD.decode(&offer.digest);
        offer.name == plain_name(&offer.name) && digest.is_ok_and(|digest| digest.len() == 32)
    };
    ensure!(
        (1..=COUNT).contains(&offers.len())
            && offers.iter().all(good)
            && offers
                .iter()
                .try_fold(0_u64, |sum, offer| sum.checked_add(offer.size))
                .is_some_and(|sum| sum <= TOTAL),
        TOO_MUCH
    );
    Ok(offers)
}

fn identifier(act: &Value, field: &str) -> Result<String> {
    let id = act[field]
        .as_str()
        .filter(|id| id.len() == 24 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    id.map(str::to_owned).context(BROKEN)
}

/// Who sends the files, and to which terminal.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Sender {
    pub device: String,
    pub revision: u64,
    pub session: u64,
}

struct Upload {
    sender: Sender,
    id: String,
    transfer: Option<String>,
    offers: Vec<Offer>,
    bytes: Vec<Zeroizing<Vec<u8>>>,
    expires: u64,
}

impl Upload {
    fn size(&self) -> u64 {
        self.offers.iter().map(|offer| offer.size).sum()
    }
}

/// The files that are on their way to terminals of this computer.
#[derive(Default)]
pub(super) struct Inbox(Vec<Upload>);

/// Whether this action belongs to files for a terminal.
pub(super) fn handles(act: &Value) -> bool {
    act["what"] == "attachment-terminal"
        || act["scope"] == "terminal"
            && matches!(
                act["what"].as_str(),
                Some("attachment-begin" | "attachment-chunk")
            )
}

impl Inbox {
    pub fn clear(&mut self, device: &str) {
        self.0.retain(|upload| upload.sender.device != device);
    }

    /// Returns the paths once all files are here and whole.
    pub fn receive(
        &mut self,
        root: &Path,
        sender: Sender,
        now: u64,
        act: &Value,
    ) -> Result<Option<Vec<String>>> {
        self.0.retain(|upload| upload.expires > now);
        let id = identifier(act, "id")?;
        if act["what"] == "attachment-begin" {
            let transfer = (!act["transfer"].is_null())
                .then(|| identifier(act, "transfer"))
                .transpose()?;
            let offers = offers(&act["files"])?;
            self.0
                .retain(|upload| upload.sender.device != sender.device || upload.id != id);
            let upload = Upload {
                sender,
                id,
                transfer,
                bytes: offers.iter().map(|_| Default::default()).collect(),
                offers,
                expires: now.saturating_add(LIFETIME),
            };
            let waiting: u64 = self.0.iter().map(Upload::size).sum();
            ensure!(
                self.0.len() < UPLOADS && waiting + upload.size() <= TOTAL * 3,
                "This device is receiving other files. Try again in a moment."
            );
            self.0.push(upload);
            return Ok(None);
        }
        let index = self
            .0
            .iter()
            .position(|upload| upload.id == id && upload.sender == sender)
            .context(EXPIRED)?;
        if act["what"] == "attachment-chunk" {
            self.0[index].add(act, now)?;
            return Ok(None);
        }
        let upload = &self.0[index];
        let whole = upload
            .offers
            .iter()
            .zip(&upload.bytes)
            .all(|(offer, bytes)| {
                bytes.len() as u64 == offer.size && digest(bytes) == offer.digest
            });
        ensure!(
            whole && offers(&act["files"])? == upload.offers,
            "The files did not reach the device intact. Try again."
        );
        let upload = self.0.swap_remove(index);
        upload.save(root).map(Some)
    }
}

impl Upload {
    fn add(&mut self, act: &Value, now: u64) -> Result<()> {
        let transfer = act["transfer"].as_str();
        let file = act["file"]
            .as_u64()
            .and_then(|file| usize::try_from(file).ok());
        let (offer, bytes) = file
            .filter(|_| transfer == self.transfer.as_deref())
            .and_then(|file| Some((self.offers.get(file)?, self.bytes.get_mut(file)?)))
            .context(BROKEN)?;
        let data = act["data"]
            .as_str()
            .filter(|data| data.len() <= PIECE * 4 / 3)
            .context(BROKEN)?;
        let piece = Zeroizing::new(URL_SAFE_NO_PAD.decode(data).context(BROKEN)?);
        let left = (offer.size as usize).saturating_sub(bytes.len());
        ensure!(
            act["offset"].as_u64() == Some(bytes.len() as u64)
                && !piece.is_empty()
                && piece.len() == left.min(PIECE),
            BROKEN
        );
        bytes.extend(&*piece);
        self.expires = now.saturating_add(LIFETIME);
        Ok(())
    }

    /// Writes all files aside first, so that a program never finds half of
    /// an upload.
    fn save(self, root: &Path) -> Result<Vec<String>> {
        let received = root.join("received-attachments");
        let sender = received.join(&self.sender.device);
        fs::create_dir_all(&sender)?;
        let place = sender.join(&self.id);
        ensure!(
            !place.exists(),
            "These files are already here. Attach them again."
        );
        let aside = tempfile::Builder::new()
            .prefix(".incoming-")
            .tempdir_in(&received)?;
        for (index, (offer, bytes)) in self.offers.iter().zip(&self.bytes).enumerate() {
            let folder = aside.path().join((index + 1).to_string());
            fs::create_dir(&folder)?;
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(folder.join(&offer.name))?.write_all(bytes)?;
        }
        let aside = aside.keep();
        if let Err(error) = fs::rename(&aside, &place) {
            let _ = fs::remove_dir_all(&aside);
            return Err(error).context("Could not keep the files.");
        }
        let paths = self.offers.iter().enumerate().map(|(index, offer)| {
            let path = place.join((index + 1).to_string()).join(&offer.name);
            let path = path.to_str().context("Could not name the files.")?;
            Ok(path.to_owned())
        });
        paths.collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Begin,
    Piece { file: usize, offset: usize },
    Finish,
}

/// Files on their way from this computer.
pub(super) struct Sending {
    id: String,
    transfer: String,
    task: String,
    offers: Vec<Offer>,
    bytes: Vec<Zeroizing<Vec<u8>>>,
    stage: Stage,
}

impl Sending {
    pub fn new(task: String, paths: &[PathBuf]) -> Result<Self> {
        ensure!((1..=COUNT).contains(&paths.len()), TOO_MUCH);
        let mut left = TOTAL;
        let mut files = Vec::new();
        for path in paths {
            let name = path.file_name().and_then(|name| name.to_str());
            let name = plain_name(name.context("Choose a file from a folder on your computer.")?);
            ensure!(
                path.is_absolute() && fs::metadata(path)?.is_file(),
                "Choose a file from a folder on your computer."
            );
            let mut bytes = Zeroizing::new(Vec::new());
            fs::File::open(path)?
                .take(left + 1)
                .read_to_end(&mut bytes)?;
            left = left.checked_sub(bytes.len() as u64).context(TOO_MUCH)?;
            let offer = Offer {
                name,
                size: bytes.len() as u64,
                digest: digest(&bytes),
            };
            files.push((offer, bytes));
        }
        let (offers, bytes) = files.into_iter().unzip();
        Ok(Self {
            id: request_id()?,
            transfer: request_id()?,
            task,
            offers,
            bytes,
            stage: Stage::Begin,
        })
    }

    pub fn started(&self) -> bool {
        self.stage != Stage::Begin
    }

    /// Names one step, so that an old answer cannot confirm the next one.
    fn receipt(&self) -> String {
        match self.stage {
            Stage::Begin => format!("begin-{}", self.id),
            Stage::Piece { file, offset } => format!("{file}-{offset}-{}", self.id),
            Stage::Finish => self.id.clone(),
        }
    }

    pub fn note(&self, at: u64) -> Value {
        let mut act = match self.stage {
            Stage::Begin => {
                json!({"what": "attachment-begin", "files": self.offers, "transfer": self.transfer})
            }
            Stage::Piece { file, offset } => {
                let bytes = &self.bytes[file];
                let piece = &bytes[offset..(offset + PIECE).min(bytes.len())];
                json!({"what": "attachment-chunk", "file": file, "offset": offset,
                    "transfer": self.transfer, "data": URL_SAFE_NO_PAD.encode(piece)})
            }
            Stage::Finish => json!({"what": "attachment-terminal", "files": self.offers}),
        };
        act["task"] = json!(self.task);
        act["id"] = json!(self.id);
        if self.stage != Stage::Finish {
            act["scope"] = json!("terminal");
        }
        json!({"kind": "act", "n": self.receipt(), "at": at, "act": act})
    }

    /// Returns the paths on the other device after the last step.
    pub fn receive(&mut self, note: &Value) -> Option<Result<Option<Vec<String>>>> {
        (note["kind"] == "acted" && note["n"] == self.receipt()).then(|| self.advance(note))
    }

    fn advance(&mut self, note: &Value) -> Result<Option<Vec<String>>> {
        if note["ok"] != true {
            let words = note["message"].as_str().unwrap_or(BROKEN);
            anyhow::bail!("{}", words.chars().take(240).collect::<String>());
        }
        let next = match self.stage {
            Stage::Begin => self.piece(0, 0),
            Stage::Piece { file, offset } => self.piece(file, offset + PIECE),
            Stage::Finish => return self.paths(&note["paths"]).map(Some),
        };
        self.stage = next;
        Ok(None)
    }

    /// The next piece from here on. An empty file has none.
    fn piece(&self, file: usize, offset: usize) -> Stage {
        let left = self.bytes.iter().enumerate().skip(file);
        for (index, bytes) in left {
            let offset = if index == file { offset } else { 0 };
            if offset < bytes.len() {
                return Stage::Piece {
                    file: index,
                    offset,
                };
            }
        }
        Stage::Finish
    }

    fn paths(&self, value: &Value) -> Result<Vec<String>> {
        let paths: Vec<String> = serde_json::from_value(value.clone()).unwrap_or_default();
        let good = |path: &String| {
            let bytes = path.as_bytes();
            let drive = bytes.len() > 2
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'\\' | b'/');
            (drive || path.starts_with('/'))
                && path.len() <= 2_000
                && !path.chars().any(char::is_control)
        };
        ensure!(
            paths.len() == self.offers.len() && paths.iter().all(good),
            "Couldn’t read the uploaded file paths."
        );
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sender() -> Sender {
        Sender {
            device: "desk".into(),
            revision: 3,
            session: 7,
        }
    }

    #[test]
    fn names_are_plain_on_every_system() {
        assert_eq!(plain_name("report.pdf"), "report.pdf");
        assert_eq!(plain_name("a/b:c*.txt"), "a_b_c_.txt");
        assert_eq!(plain_name(" . "), "Attachment");
        assert_eq!(plain_name("..."), "Attachment");
        assert_eq!(plain_name("trailing. . "), "trailing");
        assert_eq!(plain_name("CON.txt"), "_CON.txt");
        assert_eq!(plain_name("lpt¹"), "_lpt¹");
        assert_eq!(plain_name("compass.png"), "compass.png");
        let long = plain_name(&format!("{}.jpeg", "ü".repeat(200)));
        assert_eq!((long.chars().count(), long.ends_with("ü.jpeg")), (80, true));
        assert_eq!(plain_name(&long), long);
    }

    #[test]
    fn files_arrive_whole_in_a_folder_of_their_own() {
        let here = tempfile::tempdir().unwrap();
        let there = tempfile::tempdir().unwrap();
        let big: Vec<u8> = (0..PIECE + 9).map(|n| n as u8).collect();
        let files = [
            ("big file.bin", big),
            ("empty.txt", Vec::new()),
            ("a.txt", b"hi".to_vec()),
        ];
        let paths = files.each_ref().map(|(name, bytes)| {
            let path = here.path().join(name);
            fs::write(&path, bytes).unwrap();
            path
        });
        let mut sending = Sending::new("7".into(), &paths).unwrap();
        let mut inbox = Inbox::default();
        let mut steps = 0;
        let received = loop {
            let note = sending.note(steps);
            assert!(handles(&note["act"]));
            let paths = inbox
                .receive(there.path(), sender(), 50, &note["act"])
                .unwrap();
            let answer = json!({"kind": "acted", "n": note["n"], "ok": true, "paths": paths});
            steps += 1;
            if let Some(paths) = sending.receive(&answer).unwrap().unwrap() {
                break paths;
            }
            // The same answer cannot confirm another step.
            assert!(sending.receive(&answer).is_none());
        };
        // Begin, two pieces of the first file, one of the last and the end.
        assert_eq!(steps, 5);
        for ((name, bytes), path) in files.iter().zip(&received) {
            assert!(path.ends_with(name) && Path::new(path).starts_with(there.path()));
            assert_eq!(&fs::read(path).unwrap(), bytes);
        }
        let folder = there.path().join("received-attachments");
        let rest = fs::read_dir(folder).unwrap().count();
        assert_eq!(rest, 1, "nothing stays aside");
        assert!(inbox.0.is_empty());
    }

    #[test]
    fn a_changed_file_or_another_sender_is_refused() {
        let there = tempfile::tempdir().unwrap();
        let mut inbox = Inbox::default();
        let id = "a".repeat(24);
        let offer = json!([{"name": "a.txt", "size": 2, "digest": digest(b"hi")}]);
        let begin =
            json!({"what": "attachment-begin", "scope": "terminal", "id": id, "files": offer});
        let piece = |data: &[u8], offset: u64| {
            json!({"what": "attachment-chunk", "scope": "terminal", "id": id, "file": 0,
                "offset": offset, "data": URL_SAFE_NO_PAD.encode(data)})
        };
        let finish = json!({"what": "attachment-terminal", "id": id, "files": offer});
        let mut act =
            |sender: Sender, now, act: &Value| inbox.receive(there.path(), sender, now, act);
        act(sender(), 1, &begin).unwrap();
        assert!(act(sender(), 1, &finish).is_err(), "nothing came yet");
        let other = Sender {
            session: 8,
            ..sender()
        };
        assert!(act(other, 1, &piece(b"hi", 0)).is_err());
        assert!(act(sender(), 1, &piece(b"hi", 1)).is_err());
        assert!(act(sender(), 1, &piece(b"h", 0)).is_err());
        act(sender(), 1, &piece(b"ho", 0)).unwrap();
        assert!(act(sender(), 1, &finish).is_err(), "other bytes");
        act(sender(), 2, &begin).unwrap();
        assert!(
            act(sender(), 2 + LIFETIME, &piece(b"hi", 0)).is_err(),
            "too late"
        );
        assert!(!there.path().join("received-attachments").exists());

        let many = json!(
            (0..9)
                .map(|_| json!({"name": "a", "size": 0, "digest": digest(b"")}))
                .collect::<Vec<_>>()
        );
        assert!(offers(&many).is_err());
        let hidden = json!([{"name": "../a", "size": 0, "digest": digest(b"")}]);
        assert!(offers(&hidden).is_err());
        let huge = json!([{"name": "a", "size": TOTAL + 1, "digest": digest(b"")}]);
        assert!(offers(&huge).is_err());
    }
}
