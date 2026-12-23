//! References to pictures on a Codex user's own record. A preview request
//! carries only the session, card and attachment ID. Recheck all three
//! against the original rollout before opening any bytes.
use super::{Provider, outside, row};
use crate::codex::images;
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};
use togle_session::ImageAttachment;

mod caption;
mod clipboard;

const UNAVAILABLE: &str = "This picture is unavailable.";
/// An 8 MiB image in base64 and its containing JSON. The transcript's
/// ordinary record limit still applies to tools and unrelated events.
pub(in crate::cli) const MAX_RECORD: usize = 12 * 1024 * 1024;
const MAX_IMAGES: usize = 16;

pub(in crate::cli) fn user_record(line: &[u8]) -> bool {
    let head = &line[..line.len().min(1024)];
    let contains = |s: &[u8]| head.windows(s.len()).any(|w| w == s);
    contains(b"event_msg")
        && (contains(b"user_message")
            || contains(b"item_completed")
                && (contains(b"UserMessage") || contains(b"userMessage")))
}

#[derive(Clone, Copy)]
enum Photo<'a> {
    Inline(&'a str),
    Local(&'a str),
}

impl<'a> Photo<'a> {
    fn inline(value: &'a Value) -> Self {
        let url = value
            .as_str()
            .or_else(|| value["url"].as_str())
            .or_else(|| value["image_url"].as_str())
            .unwrap_or_default();
        Self::Inline(url)
    }

    fn local(value: &'a Value) -> Self {
        Self::Local(
            value
                .as_str()
                .or_else(|| value["path"].as_str())
                .unwrap_or_default(),
        )
    }

    fn read(self, pasted: Option<&Path>) -> Result<Vec<u8>> {
        match self {
            Self::Local(file) => {
                images::read_pasted_in(pasted.context(UNAVAILABLE)?, Path::new(file))
            }
            Self::Inline(url) => {
                let (header, encoded) = url.split_once(',').context(UNAVAILABLE)?;
                let png = header.eq_ignore_ascii_case("data:image/png;base64");
                ensure!(
                    png || header.eq_ignore_ascii_case("data:image/jpeg;base64"),
                    UNAVAILABLE
                );
                ensure!(
                    encoded.len() as u64 <= 4 * images::MAX_BYTES.div_ceil(3),
                    UNAVAILABLE
                );
                let bytes = STANDARD.decode(encoded)?;
                let actual = images::validated_type(&bytes)?;
                ensure!(png == (actual == "image/png"), UNAVAILABLE);
                Ok(bytes)
            }
        }
    }
}

pub(in crate::cli) struct User<'a> {
    pub words: String,
    photos: Vec<Photo<'a>>,
}

impl User<'_> {
    pub(in crate::cli) fn attachments(&self, thread: &str, position: u64) -> Vec<ImageAttachment> {
        self.photos
            .iter()
            .enumerate()
            .map(|(index, photo)| {
                let mut digest = Sha256::new();
                digest.update(thread);
                digest.update(position.to_le_bytes());
                digest.update([index as u8, u8::from(matches!(photo, Photo::Inline(_)))]);
                digest.update(self.words.as_bytes());
                digest.update([0]);
                let source = match photo {
                    Photo::Local(s) | Photo::Inline(s) => s,
                };
                digest.update(source.as_bytes());
                let bytes = digest.finalize();
                // Keep IDs stable across refreshes, within the exact integer
                // range of older clients and away from native sequential IDs.
                let id = u64::from_le_bytes(bytes[..8].try_into().unwrap());
                ImageAttachment {
                    id: (1 << 52) | (id & ((1 << 52) - 1)),
                    name: format!("Image {}", index + 1),
                    copied: false,
                }
            })
            .collect()
    }
}

/// The two supported Codex layouts. Never inspect tool payloads, assistant
/// responses or arbitrary local paths to construct an attachment.
pub(in crate::cli) fn user<'a>(
    payload: &'a Value,
    thread: &str,
    paginated: bool,
) -> Option<User<'a>> {
    if !payload["thread_id"].is_null() && payload["thread_id"] != thread {
        return None;
    }
    let mut photos = Vec::new();
    let mut texts = Vec::new();
    if paginated {
        let item = &payload["item"];
        if payload["type"] != "item_completed"
            || payload["thread_id"] != thread
            || !matches!(item["type"].as_str(), Some("UserMessage" | "userMessage"))
        {
            return None;
        }
        for part in item["content"].as_array()? {
            match part["type"].as_str() {
                Some("local_image" | "localImage") => photos.push(Photo::local(part)),
                Some("image" | "input_image") => photos.push(Photo::inline(part)),
                Some("text" | "Text" | "input_text" | "output_text") => {
                    if let Some(text) = part["text"].as_str() {
                        texts.push((text, part));
                    }
                }
                _ => {}
            }
            if photos.len() > MAX_IMAGES {
                return None;
            }
        }
    } else {
        if payload["type"] != "user_message" {
            return None;
        }
        for name in ["images", "local_images"] {
            for item in payload[name].as_array().into_iter().flatten() {
                photos.push(if name == "images" {
                    Photo::inline(item)
                } else {
                    Photo::local(item)
                });
                if photos.len() > MAX_IMAGES {
                    return None;
                }
            }
        }
        texts.push((payload["message"].as_str().unwrap_or_default(), payload));
    }
    if let Some((last, _)) = texts.last_mut()
        && last.contains("paste-")
        && let Some(root) = crate::local::earlier_dev()
    {
        let (body, files) = clipboard::pastes(last, &root.join("pasted"));
        *last = body;
        for file in files {
            if !photos
                .iter()
                .any(|photo| matches!(photo, Photo::Local(s) if *s == file))
            {
                photos.push(Photo::Local(file));
            }
        }
    }
    if photos.is_empty() || photos.len() > MAX_IMAGES {
        return None;
    }
    let words = caption::words(&texts, photos.len());
    Some(User { words, photos })
}

fn line(file: &mut File, limit: usize) -> Result<Value> {
    let mut buffer = Vec::new();
    BufReader::new(file.take(limit as u64)).read_until(b'\n', &mut buffer)?;
    ensure!(buffer.last() == Some(&b'\n'), UNAVAILABLE);
    Ok(serde_json::from_slice(&buffer)?)
}

fn read(
    file: &mut File,
    thread: &str,
    message: &str,
    image: u64,
    pasted: Option<&Path>,
) -> Result<Vec<u8>> {
    let at: u64 = message.strip_prefix("cli-").context(UNAVAILABLE)?.parse()?;
    ensure!(
        at > 0 && message == format!("cli-{at}") && at < file.metadata()?.len(),
        UNAVAILABLE
    );
    file.seek(SeekFrom::Start(0))?;
    let header = line(file, 2 * 1024 * 1024)?;
    ensure!(
        header["type"] == "session_meta" && header["payload"]["id"] == thread,
        UNAVAILABLE
    );
    let paginated = header["payload"]["history_mode"] == "paginated";
    file.seek(SeekFrom::Start(at - 1))?;
    let mut separator = [0];
    file.read_exact(&mut separator)?;
    ensure!(separator[0] == b'\n', UNAVAILABLE);
    let entry = line(file, MAX_RECORD)?;
    ensure!(entry["type"] == "event_msg", UNAVAILABLE);
    let user = user(&entry["payload"], thread, paginated).context(UNAVAILABLE)?;
    let index = user
        .attachments(thread, at)
        .iter()
        .position(|item| item.id == image)
        .context(UNAVAILABLE)?;
    match user.photos[index].read(pasted) {
        Err(_) if matches!(user.photos[index], Photo::Local(_)) => {
            clipboard::embedded(file, at, thread, &entry["payload"], &user, index)
        }
        result => result,
    }
}

pub(crate) fn picture(root: &Path, session: u64, message: &str, image: u64) -> Result<Vec<u8>> {
    ensure!(outside(root, session), UNAVAILABLE);
    let row = row(root, session)
        .filter(|row| row.profile.provider == Provider::Codex)
        .context(UNAVAILABLE)?;
    let source = row.source(root)?;
    // Bind to the same account under this host root even when the original
    // project directory has since gone away. No Continue permission needed.
    ensure!(
        source.binding.home().canonicalize()? == row.home.canonicalize()?,
        UNAVAILABLE
    );
    let pasted = crate::local::earlier_dev().map(|folder| folder.join("pasted"));
    read(
        &mut File::open(source.file()?)?,
        &row.thread,
        message,
        image,
        pasted.as_deref(),
    )
    .map_err(|_| anyhow::anyhow!(UNAVAILABLE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

    #[test]
    fn local_images_are_confined_to_managed_pastes() -> Result<()> {
        let root = tempfile::tempdir()?;
        let pasted = root.path().join("pasted");
        fs::create_dir(&pasted)?;
        let inside = pasted.join("paste-20261220-104412.png");
        let outside = root.path().join("paste-20261220-104412.png");
        let png = STANDARD.decode(PNG)?;
        fs::write(&inside, &png)?;
        fs::write(&outside, &png)?;
        let load = |path: &Path| Photo::Local(path.to_str().unwrap()).read(Some(&pasted));
        assert_eq!(load(&inside)?, png);
        assert!(load(&outside).is_err());
        assert!(load(&pasted.join("..").join(outside.file_name().unwrap())).is_err());
        let alias = pasted.join("paste-copy.png");
        fs::hard_link(&outside, &alias)?;
        assert!(load(&alias).is_err());
        #[cfg(unix)]
        {
            let link = pasted.join("paste-link.png");
            std::os::unix::fs::symlink(&outside, &link)?;
            assert!(load(&link).is_err());
        }
        let fake = format!("data:image/jpeg;base64,{PNG}");
        assert!(Photo::Inline(&fake).read(None).is_err());
        assert!(
            Photo::Inline("https://example.invalid/image.png")
                .read(None)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn an_attachment_belongs_to_the_exact_user_record() {
        let row = json!({"type":"user_message","message":"[Image #1] Compare",
            "images":[format!("data:image/png;base64,{PNG}")]});
        let request = user(&row, "thread", false).unwrap();
        assert_eq!(request.words, "Compare");
        let id = request.attachments("thread", 115)[0].id;
        assert_ne!(id, request.attachments("other", 115)[0].id);
        assert_ne!(id, request.attachments("thread", 116)[0].id);
        let mut changed = row.clone();
        changed["message"] = "New words".into();
        assert_ne!(
            id,
            user(&changed, "thread", false)
                .unwrap()
                .attachments("thread", 115)[0]
                .id
        );
        changed["type"] = "agent_message".into();
        assert!(user(&changed, "thread", false).is_none());
        changed["type"] = "user_message".into();
        changed["thread_id"] = "helper".into();
        assert!(user(&changed, "thread", false).is_none());
    }
}
