use super::Package;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha512};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use ureq::http::{HeaderMap, HeaderValue, StatusCode};

const MAX_DOWNLOAD: usize = 320 * 1024 * 1024;
// Each exchange includes the whole body. A slow transfer can continue from its
// last byte, but an unavailable registry must not keep the installer busy forever.
const ATTEMPTS: u32 = 6;
const EXCHANGE: Duration = Duration::from_secs(600);
const STOPPED: &str = "The agent download stopped before it finished";
const INVALID: &str = "The agent registry returned an unexpected file range";
const OVERSIZE: &str = "The agent archive exceeds the package size limit";

#[derive(Default)]
pub(super) struct Progress {
    received: AtomicUsize,
    total: AtomicUsize,
}

impl Progress {
    pub fn snapshot(&self) -> togle_session::InstallProgress {
        let received = self.received.load(Ordering::Acquire) as u64;
        let total = self.total.load(Ordering::Relaxed) as u64;
        togle_session::InstallProgress {
            received,
            total: (total > 0).then_some(total),
        }
    }
}

pub(super) fn download(package: &Package, archive: &Path, progress: &Progress) -> Result<()> {
    let agent = crate::network::agent(EXCHANGE);
    let mut file = File::options().write(true).create_new(true).open(archive)?;
    let mut digest = Sha512::new();
    let mut offset = 0;
    let mut size = None;
    let mut etag: Option<HeaderValue> = None;
    let mut buffer = [0; 32 * 1024];
    for attempt in 0..ATTEMPTS {
        if attempt > 0 && !cfg!(test) {
            std::thread::sleep(Duration::from_secs(1 << (attempt - 1)));
        }
        let mut request = agent
            .get(&package.url)
            .header("Accept-Encoding", "identity")
            .header("Range", format!("bytes={offset}-"))
            .config()
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(45)))
            .build();
        if let Some(tag) = &etag {
            request = request.header("If-Range", tag.clone());
        }
        let mut response = match request.call() {
            Ok(response) => response,
            Err(
                ureq::Error::Io(_)
                | ureq::Error::Timeout(_)
                | ureq::Error::ConnectionFailed
                | ureq::Error::StatusCode(408 | 502..=504),
            ) => continue,
            Err(_) => bail!("Could not download the verified agent package"),
        };
        let headers = response.headers();
        let length = archive_size(response.status(), headers, offset)?;
        if let Some(expected) = size {
            ensure!(length == Some(expected), INVALID);
        }
        if let Some(bytes) = length {
            progress.total.store(bytes, Ordering::Relaxed);
            size = Some(bytes);
        }
        if let Some(tag) = headers.get("etag") {
            if let Some(expected) = &etag {
                ensure!(tag == expected, INVALID);
            } else if tag.as_bytes().starts_with(b"\"") {
                etag = Some(tag.clone());
            }
        }
        let mut body = response.body_mut().as_reader();
        loop {
            let count = match body.read(&mut buffer) {
                Ok(0) if size.is_none_or(|expected| expected == offset) => {
                    ensure!(
                        offset > 0 && STANDARD.encode(digest.finalize()) == package.digest,
                        "The agent package did not pass verification"
                    );
                    file.sync_all()?;
                    return Ok(());
                }
                Ok(0) | Err(_) => break,
                Ok(count) => count,
            };
            offset += count;
            ensure!(offset <= MAX_DOWNLOAD, OVERSIZE);
            ensure!(size.is_none_or(|expected| offset <= expected), INVALID);
            file.write_all(&buffer[..count])?;
            digest.update(&buffer[..count]);
            progress.received.store(offset, Ordering::Release);
        }
    }
    bail!(STOPPED)
}

// The registry can ignore the initial Range request. Once bytes have been
// written we only accept the exact remaining suffix of this same archive.
fn archive_size(status: StatusCode, headers: &HeaderMap, offset: usize) -> Result<Option<usize>> {
    let length = headers
        .get("content-length")
        .map(|value| value.to_str().ok()?.parse::<usize>().ok())
        .map(|v| v.context(INVALID))
        .transpose()?;
    ensure!(length.is_none_or(|n| n <= MAX_DOWNLOAD), OVERSIZE);
    if status == StatusCode::OK && offset == 0 && !headers.contains_key("content-range") {
        return Ok(length);
    }
    ensure!(status == StatusCode::PARTIAL_CONTENT, INVALID);
    let (range, size) = headers
        .get("content-range")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("bytes "))
        .and_then(|value| value.split_once('/'))
        .context(INVALID)?;
    let size = size.parse::<usize>().context(INVALID)?;
    ensure!(size <= MAX_DOWNLOAD, OVERSIZE);
    ensure!(
        offset < size
            && range == format!("{offset}-{}", size - 1)
            && length.is_none_or(|n| n == size - offset),
        INVALID
    );
    Ok(Some(size))
}

#[cfg(test)]
mod tests;
