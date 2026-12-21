use crate::codex::dev_home;
use anyhow::{Context, Result, ensure};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub(crate) const MAX_BYTES: u64 = 8 * 1024 * 1024;

pub fn copy(source: &Path) -> Result<(String, PathBuf)> {
    ensure!(
        source.is_absolute() && source.symlink_metadata()?.is_file(),
        "Choose a local PNG or JPEG file"
    );
    let input = File::open(source)?;
    let metadata = input.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_BYTES,
        "Choose a PNG or JPEG up to 8 MB"
    );
    let asset = stage(&dev_home()?.join("attachments"), input)?;
    ensure!(
        asset.path().to_str().is_some(),
        "Choose a Unicode Native Dev data path for image attachments"
    );
    let (_, path) = asset.keep()?;
    let name: String = source
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .filter(|value| {
            !value.is_control()
                && !matches!(value, '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .take(180)
        .collect();
    Ok((name, path))
}

pub(crate) fn suffix(header: &[u8]) -> Result<&'static str> {
    ensure!(header.len() >= 8, "The image file is incomplete");
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok(".png")
    } else if header.starts_with(b"\xff\xd8\xff") {
        Ok(".jpg")
    } else {
        anyhow::bail!("Choose a PNG or JPEG image");
    }
}

pub(crate) fn stage(folder: &Path, mut input: impl Read) -> Result<tempfile::NamedTempFile> {
    let mut header = [0; 8];
    input
        .read_exact(&mut header)
        .context("The image file is incomplete")?;
    let suffix = suffix(&header)?;
    fs::create_dir_all(folder)?;
    let mut asset = tempfile::Builder::new()
        .prefix("image-")
        .suffix(suffix)
        .tempfile_in(folder)?;
    asset.write_all(&header)?;
    let more = io::copy(
        &mut input.take(MAX_BYTES + 1 - header.len() as u64),
        &mut asset,
    )?;
    ensure!(
        more + header.len() as u64 <= MAX_BYTES,
        "Choose a PNG or JPEG up to 8 MB"
    );
    asset.as_file().sync_all()?;
    Ok(asset)
}
