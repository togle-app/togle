//! Fetch one local message attachment. Decode outside the terminal and host
//! locks, and keep the result within the ordinary local IPC frame budget.
use super::Host;
use super::table::Mutex;
use crate::{cli::found, codex};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use togle_session::Reply;

pub(super) fn load(
    host: &Mutex<Host>,
    session: u64,
    message: &str,
    image: u64,
    large: bool,
) -> Result<Reply> {
    let root = codex::dev_home()?;
    if found::outside(&root, session) {
        return external_picture(&root, session, message, image, large);
    }
    ensure!(
        !message.is_empty() && message.len() <= 512,
        "Invalid message"
    );
    #[cfg(feature = "reach-setup")]
    {
        use anyhow::Context;
        let source = host
            .lock()
            .unwrap()
            .cli
            .get(&session)
            .and_then(|agent| agent.shared_picture_asset(message, image))
            .context("This attachment is unavailable.")?;
        render(&codex::images::read_shared(&source)?.bytes, large)
    }
    #[cfg(not(feature = "reach-setup"))]
    {
        let _ = host;
        anyhow::bail!("This attachment is unavailable.")
    }
}

pub(crate) fn external_picture(
    root: &std::path::Path,
    session: u64,
    message: &str,
    image: u64,
    large: bool,
) -> Result<Reply> {
    ensure!(
        !message.is_empty() && message.len() <= 512,
        "Invalid message"
    );
    let bytes = found::picture(root, session, message, image)?;
    render(&bytes, large)
}

fn render(bytes: &[u8], large: bool) -> Result<Reply> {
    codex::images::validated_type(bytes)?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let source = reader.decode()?;
    let (w, h) = if large { (1024, 720) } else { (416, 272) };
    let pixels = if source.width() > w || source.height() > h {
        source.thumbnail(w, h)
    } else {
        source
    }
    .into_rgba8();
    Ok(Reply::ChatPicture {
        width: pixels.width(),
        height: pixels.height(),
        rgba: STANDARD.encode(pixels.as_raw()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_images_before_ipc_and_preserves_aspect_ratio() {
        let image = image::DynamicImage::new_rgb8(1400, 700);
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        for (large, dimensions) in [(false, (416, 208)), (true, (1024, 512))] {
            let reply = render(png.get_ref(), large).unwrap();
            assert!(serde_json::to_vec(&reply).unwrap().len() < 4 * 1024 * 1024);
            let Reply::ChatPicture {
                width,
                height,
                rgba,
            } = reply
            else {
                panic!()
            };
            assert_eq!((width, height), dimensions);
            assert_eq!(
                STANDARD.decode(rgba).unwrap().len(),
                (width * height * 4) as usize
            );
        }
        assert!(render(b"not a picture", false).is_err());
    }
}
