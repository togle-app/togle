use super::Peer;
use crate::codex::images::{MAX_BYTES, validated_type};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const CHUNK: usize = 96 * 1024;
const MAX_UPLOADS: usize = 3;
const LIFETIME: u64 = 2 * 60 * 1000;

#[derive(Deserialize, PartialEq, Eq)]
struct Offer {
    name: String,
    size: u64,
    digest: String,
}

impl Offer {
    fn read(value: &Value) -> Result<Self> {
        let [offer]: [Self; 1] =
            serde_json::from_value(value.clone()).context("Choose one image for this reply")?;
        ensure!(
            (1..=MAX_BYTES).contains(&offer.size)
                && (1..=80).contains(&offer.name.len())
                && offer.name.trim() == offer.name
                && !offer.name.contains(['/', '\\', ':'])
                && !offer.name.chars().any(|ch| ch.is_control()
                    || matches!(ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                && offer.digest.len() == 43
                && URL_SAFE_NO_PAD
                    .decode(&offer.digest)
                    .is_ok_and(|digest| digest.len() == 32),
            "The image offer is invalid"
        );
        Ok(offer)
    }
}

#[derive(PartialEq, Eq)]
struct Target {
    device: String,
    owner: String,
    membership: u64,
    revision: u64,
    connection: String,
    folder: PathBuf,
    session: u64,
    id: String,
    transfer: String,
}

impl Target {
    fn read(peer: &Peer<'_>, folder: &Path, session: u64, request: &Value) -> Result<Self> {
        let id = identifier(request, "id")?;
        let transfer = identifier(request, "transfer")?;
        Ok(Self {
            device: peer.pass.keys.device.clone(),
            owner: peer.book.owner().device.clone(),
            membership: peer.pass.membership(),
            revision: peer.book.revision(),
            connection: peer.connection.into(),
            folder: folder.into(),
            session,
            id,
            transfer,
        })
    }
}

struct Upload {
    target: Target,
    offer: Offer,
    bytes: Zeroizing<Vec<u8>>,
    expires: u64,
}

#[derive(Default)]
pub(super) struct Uploads(Vec<Upload>);

impl Uploads {
    pub fn clear(&mut self, device: &str) {
        self.0.retain(|upload| upload.target.device != device);
    }

    pub fn expire(&mut self, now: u64, revision: u64) {
        self.0
            .retain(|upload| upload.expires > now && upload.target.revision == revision);
    }

    pub fn receive(
        &mut self,
        peer: &Peer<'_>,
        folder: &Path,
        session: u64,
        act: &Value,
    ) -> Result<()> {
        let target = Target::read(peer, folder, session, act)?;
        if act["what"] == "attachment-begin" {
            ensure!(act["scope"].is_null(), "This upload is for Chat");
            let offer = Offer::read(&act["files"])?;
            self.clear(&target.device);
            ensure!(
                self.0.len() < MAX_UPLOADS,
                "Wait for another image to finish uploading"
            );
            self.0.push(Upload {
                target,
                offer,
                bytes: Zeroizing::new(Vec::new()),
                expires: peer.now.saturating_add(LIFETIME),
            });
            return Ok(());
        }
        let upload = self
            .0
            .iter_mut()
            .find(|upload| upload.target == target)
            .context("Choose the image again before sending")?;
        let data = act["data"]
            .as_str()
            .filter(|data| data.len() <= CHUNK * 4 / 3)
            .context("The image chunk is invalid")?;
        let expected = upload.bytes.len();
        let remaining = upload.offer.size as usize - expected;
        ensure!(
            act["file"] == 0
                && act["scope"].is_null()
                && act["offset"].as_u64() == Some(expected as u64)
                && remaining > 0,
            "The image arrived out of order"
        );
        let bytes = Zeroizing::new(URL_SAFE_NO_PAD.decode(data)?);
        ensure!(
            bytes.len() == remaining.min(CHUNK),
            "The image chunk is incomplete"
        );
        upload.bytes.extend(&*bytes);
        Ok(())
    }

    pub fn finish(
        &mut self,
        peer: &Peer<'_>,
        folder: &Path,
        session: u64,
        act: &Value,
    ) -> Result<(String, Zeroizing<Vec<u8>>)> {
        let target = Target::read(peer, folder, session, act)?;
        let offer = Offer::read(&act["attachments"])?;
        let index = self
            .0
            .iter()
            .position(|upload| upload.target == target && upload.expires > peer.now)
            .context("The image upload expired. Send the draft again")?;
        let upload = self.0.swap_remove(index);
        ensure!(
            upload.offer == offer
                && upload.bytes.len() as u64 == offer.size
                && URL_SAFE_NO_PAD.encode(Sha256::digest(&*upload.bytes)) == offer.digest,
            "The uploaded image did not match the draft"
        );
        let content_type = validated_type(&upload.bytes)?;
        let name = offer.name.to_lowercase();
        ensure!(
            if content_type == "image/png" {
                name.ends_with(".png")
            } else {
                name.ends_with(".jpg") || name.ends_with(".jpeg")
            },
            "The image type did not match the draft"
        );
        Ok((offer.name, upload.bytes))
    }
}

fn identifier(request: &Value, field: &str) -> Result<String> {
    request[field]
        .as_str()
        .filter(|id| id.len() == 24 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_owned)
        .context("The image upload ID is invalid")
}
