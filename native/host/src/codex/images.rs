use crate::codex::dev_home;
use anyhow::{Context, Result, ensure};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub(crate) const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[cfg(feature = "reach-setup")]
pub(crate) struct SharedImage {
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

/// Read only a reviewed local selection. Neither paths nor the original filename
/// travel to a paired computer. Bound the read even if the file grows.
#[cfg(feature = "reach-setup")]
pub(crate) fn selected(source: &Path) -> Result<SharedImage> {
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
    let mut bytes = Vec::new();
    input.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == metadata.len(),
        "The selected file changed"
    );
    let content_type = validated_type(&bytes)?;
    Ok(SharedImage {
        content_type,
        bytes,
    })
}

#[cfg(feature = "reach-setup")]
impl SharedImage {
    pub(crate) fn name(&self) -> &'static str {
        if self.content_type == "image/png" {
            "Image.png"
        } else {
            "Image.jpg"
        }
    }
}

#[cfg(feature = "reach-setup")]
pub(crate) fn read_shared(source: &Path) -> Result<SharedImage> {
    read_shared_in(&dev_home()?.join("attachments"), source)
}

#[cfg(feature = "reach-setup")]
fn read_shared_in(folder: &Path, source: &Path) -> Result<SharedImage> {
    let bytes = read_in(folder, source, "image-")?;
    let content_type = validated_type(&bytes)?;
    Ok(SharedImage {
        content_type,
        bytes,
    })
}

/// A local preview is never an offer to send an attachment to another device.
pub(crate) fn read_pasted_in(folder: &Path, source: &Path) -> Result<Vec<u8>> {
    let bytes = read_in(folder, source, "paste-")?;
    validated_type(&bytes)?;
    Ok(bytes)
}

fn read_in(folder: &Path, source: &Path, prefix: &str) -> Result<Vec<u8>> {
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .context("Invalid image asset")?;
    ensure!(
        source.parent() == Some(folder)
            && name.starts_with(prefix)
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            && folder.symlink_metadata()?.is_dir()
            && source.symlink_metadata()?.is_file()
            && source.canonicalize()? == folder.canonicalize()?.join(name),
        "This image is outside Native Dev attachment storage"
    );

    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(source)?;
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() <= MAX_BYTES,
        "This image is unavailable"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            info.nlink() == 1,
            "This image is outside Native Dev attachment storage"
        );
    }
    #[cfg(windows)]
    {
        use std::mem::MaybeUninit;
        use std::os::windows::fs::MetadataExt;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, GetFileInformationByHandle,
        };
        let mut raw = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // The handle is open for the lifetime of this check. The API initializes raw on success.
        let checked = unsafe { GetFileInformationByHandle(file.as_raw_handle(), raw.as_mut_ptr()) };
        ensure!(checked != 0, "This image is unavailable");
        let details = unsafe { raw.assume_init() };
        ensure!(
            info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                && details.nNumberOfLinks == 1,
            "This image is outside Native Dev attachment storage"
        );
    }

    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == info.len(),
        "This image changed while it was opened"
    );
    let extension = suffix(&bytes)?;
    ensure!(name.ends_with(extension), "This image format changed");
    Ok(bytes)
}

pub(crate) fn validated_type(bytes: &[u8]) -> Result<&'static str> {
    ensure!(bytes.len() as u64 <= MAX_BYTES, "This picture is too large");
    let extension = suffix(bytes)?;
    let (format, content_type) = if extension == ".png" {
        (image::ImageFormat::Png, "image/png")
    } else {
        (image::ImageFormat::Jpeg, "image/jpeg")
    };
    let mut reader = image::ImageReader::with_format(io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let (width, height) = reader.into_dimensions()?;
    ensure!(
        width != 0
            && height != 0
            && width <= 8192
            && height <= 8192
            && u64::from(width) * u64::from(height) <= 16 * 1024 * 1024,
        "This picture is too large"
    );
    Ok(content_type)
}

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

#[cfg(all(test, feature = "reach-setup"))]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[test]
    fn paired_photo_bytes_only_come_from_bounded_native_image_assets() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path().join("attachments");
        let png = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")?;
        let path = stage(&folder, png.as_slice())?.keep()?.1;
        let shared = read_shared_in(&folder, &path)?;
        assert_eq!(shared.content_type, "image/png");
        assert_eq!(shared.bytes, png);
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode(
            &[32, 64, 96],
            1,
            1,
            image::ExtendedColorType::Rgb8,
        )?;
        let path = stage(&folder, jpeg.as_slice())?.keep()?.1;
        let shared = read_shared_in(&folder, &path)?;
        assert_eq!(shared.content_type, "image/jpeg");
        assert_eq!(shared.bytes, jpeg);
        let jpeg_name = folder.join("image-mislabeled.jpg");
        fs::write(&jpeg_name, &png)?;
        assert!(read_shared_in(&folder, &jpeg_name).is_err());
        let outside = root.path().join("image-outside.png");
        fs::write(&outside, &png)?;
        assert!(read_shared_in(&folder, &outside).is_err());
        let link = folder.join("image-hardlink.png");
        fs::hard_link(&outside, &link)?;
        assert!(read_shared_in(&folder, &link).is_err());
        let truncated = stage(&folder, &png[..16])?.keep()?.1;
        assert!(read_shared_in(&folder, &truncated).is_err());
        let large = File::create(folder.join("image-too-large.png"))?;
        large.set_len(MAX_BYTES + 1)?;
        assert!(read_shared_in(&folder, &folder.join("image-too-large.png")).is_err());
        Ok(())
    }
}
