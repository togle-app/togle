//! Some Codex versions record an ephemeral clipboard path along with the
//! user's embedded picture. Never open a temporary file named by a rollout.
use super::{MAX_IMAGES, MAX_RECORD, Photo, UNAVAILABLE, User, caption};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

/// The previous desktop sometimes appended its own managed paste paths
/// verbatim. Only an exact trailing list of those filenames is a picture.
pub(super) fn pastes<'a>(mut text: &'a str, root: &Path) -> (&'a str, Vec<&'a str>) {
    let mut paths = Vec::new();
    let Some(prefix) = root.to_str() else {
        return (text, paths);
    };
    while let Some(at) = text.rfind(prefix) {
        let (before, rest) = text.split_at(at);
        let rest = rest.trim_end();
        let (before, rest) = match (before.strip_suffix('"'), rest.strip_suffix('"')) {
            (Some(a), Some(b)) => (a, b),
            (None, None) => (before, rest),
            _ => break,
        };
        if !before.is_empty() && !before.ends_with(char::is_whitespace) {
            break;
        }
        let path = Path::new(rest);
        if path.parent() != Some(root) || paths.len() == MAX_IMAGES {
            break;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            break;
        };
        if !name.starts_with("paste-")
            || !(name.ends_with(".png") || name.ends_with(".jpg"))
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            break;
        }
        paths.push(rest);
        text = before.trim_end();
    }
    paths.reverse();
    (text, paths)
}

/// Look at only the immediately preceding response item. Both records
/// must describe the same user input, caption and ordered attachments.
pub(super) fn embedded(
    file: &mut File,
    at: u64,
    thread: &str,
    request: &Value,
    user: &User<'_>,
    index: usize,
) -> Result<Vec<u8>> {
    let end = at.checked_sub(1).context(UNAVAILABLE)?;
    let start = end.saturating_sub(MAX_RECORD as u64);
    file.seek(SeekFrom::Start(start))?;
    let mut buffer = Vec::new();
    file.take(end - start).read_to_end(&mut buffer)?;
    let begin = buffer
        .iter()
        .rposition(|b| *b == b'\n')
        .context(UNAVAILABLE)?
        + 1;
    let entry: Value = serde_json::from_slice(&buffer[begin..])?;
    let p = &entry["payload"];
    ensure!(
        entry["type"] == "response_item"
            && p["type"] == "message"
            && p["role"] == "user"
            && (p["thread_id"].is_null() || p["thread_id"] == thread)
            && (p["turn_id"].is_null()
                || request["turn_id"].is_null()
                || p["turn_id"] == request["turn_id"]),
        UNAVAILABLE
    );
    let mut images = Vec::new();
    let mut words = Vec::new();
    for part in p["content"].as_array().context(UNAVAILABLE)? {
        match part["type"].as_str() {
            Some("input_image" | "image") => {
                ensure!(images.len() < user.photos.len(), UNAVAILABLE);
                images.push(Photo::inline(part));
            }
            Some("input_text" | "text") => {
                let text = part["text"].as_str().context(UNAVAILABLE)?;
                if text != "</image>"
                    && text != format!("<image name=[Image #{}]>", images.len() + 1)
                {
                    words.push((text, part));
                }
            }
            _ => anyhow::bail!(UNAVAILABLE),
        }
    }
    ensure!(
        images.len() == user.photos.len()
            && caption::words(&words, images.len()).trim() == user.words.trim(),
        UNAVAILABLE
    );
    images[index].read(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn only_trailing_managed_paste_paths_are_normalized() {
        let root = Path::new("Togle Dev").join("pasted");
        let first = root.join("paste-one.png");
        let second = root.join("paste-two.png");
        let text = format!("Compare {} \"{}\"", first.display(), second.display());
        assert_eq!(
            pastes(&text, &root),
            (
                "Compare",
                vec![first.to_str().unwrap(), second.to_str().unwrap()]
            )
        );
        let text = format!("The file {} is missing.", first.display());
        assert_eq!(pastes(&text, &root), (text.as_str(), vec![]));
    }

    #[test]
    fn an_expired_temp_reference_can_show_only_the_corresponding_embedded_input() -> Result<()> {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let mut file = tempfile::tempfile()?;
        writeln!(
            file,
            "{}",
            json!({"type":"session_meta","payload":{"id":"main"}})
        )?;
        writeln!(
            file,
            "{}",
            json!({"type":"response_item","payload":{"type":"message","role":"user",
            "content":[{"type":"input_image","image_url":format!("data:image/png;base64,{png}")},
                {"type":"input_text","text":"Look here"}]}})
        )?;
        let at = file.stream_position()?;
        let mut user = User {
            words: "Look here".into(),
            photos: vec![Photo::Local("private.png")],
        };
        assert_eq!(
            embedded(&mut file, at, "main", &Value::Null, &user, 0)?,
            STANDARD.decode(png)?
        );
        user.words = "Other".into();
        assert!(embedded(&mut file, at, "main", &Value::Null, &user, 0).is_err());
        Ok(())
    }
}
