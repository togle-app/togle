use super::Peer;
use crate::codex::images::{SharedImage, read_shared};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

const CHUNK: usize = 96 * 1024;
const MAX_OFFERS: usize = 1024;
const MAX_IMAGES: usize = 3;
const LIFETIME: u64 = 10 * 60 * 1000;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Location {
    pub session: u64,
    pub before: Option<String>,
    pub history_allowed: bool,
    pub message: String,
    pub image: u64,
}

struct Offer {
    id: String,
    scope: Scope,
    location: Location,
    expires: u64,
    image: Option<SharedImage>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Scope {
    owner: String,
    device: String,
    membership: u64,
    revision: u64,
    folder: PathBuf,
}

impl Scope {
    pub fn new(peer: &Peer<'_>, folder: &Path) -> Self {
        Self {
            owner: peer.book.owner().device.clone(),
            device: peer.pass.keys.device.clone(),
            membership: peer.pass.membership(),
            revision: peer.book.revision(),
            folder: folder.to_path_buf(),
        }
    }
}

#[derive(Default)]
pub(super) struct Pictures {
    offers: VecDeque<Offer>,
}

impl Pictures {
    pub fn clear(&mut self, device: &str) {
        self.offers.retain(|offer| offer.scope.device != device);
    }

    pub fn offer(&mut self, now: u64, scope: &Scope, location: Location) -> Option<String> {
        self.offers.retain(|offer| offer.expires > now);
        if let Some(offer) = self
            .offers
            .iter()
            .find(|offer| offer.location == location && offer.scope == *scope)
        {
            return Some(offer.id.clone());
        }

        let mut random = [0; 32];
        getrandom::fill(&mut random).ok()?;
        let id = URL_SAFE_NO_PAD.encode(random);
        if self.offers.len() == MAX_OFFERS {
            self.offers.pop_front();
        }
        self.offers.push_back(Offer {
            id: id.clone(),
            scope: scope.clone(),
            location,
            expires: now.saturating_add(LIFETIME),
            image: None,
        });
        Some(id)
    }

    pub fn locate(
        &mut self,
        now: u64,
        scope: &Scope,
        session: u64,
        picture: &str,
    ) -> Option<Location> {
        self.offers.retain(|offer| offer.expires > now);
        self.offers
            .iter()
            .find(|offer| {
                offer.id == picture && offer.location.session == session && offer.scope == *scope
            })
            .map(|offer| offer.location.clone())
    }

    // Resolve the current page and confirmed asset before using a buffered chunk.
    pub fn chunk(&mut self, picture: &str, source: &Path, offset: usize) -> Option<Value> {
        let index = self.offers.iter().position(|offer| offer.id == picture)?;
        let mut offer = self.offers.remove(index)?;
        if offset == 0 && offer.image.is_none() {
            offer.image = read_shared(source).ok();
        }
        let value = offer
            .image
            .as_ref()
            .and_then(|image| encode_chunk(image, offset));
        // A phone may request the remaining offsets concurrently and in any order.
        self.offers.push_back(offer);
        for offer in self
            .offers
            .iter_mut()
            .rev()
            .filter(|offer| offer.image.is_some())
            .skip(MAX_IMAGES)
        {
            offer.image = None;
        }
        value
    }
}

fn encode_chunk(image: &SharedImage, offset: usize) -> Option<Value> {
    if offset >= image.bytes.len() || !offset.is_multiple_of(CHUNK) {
        return None;
    }
    let bytes = &image.bytes[offset..image.bytes.len().min(offset + CHUNK)];
    Some(
        json!({"type": image.content_type, "size": image.bytes.len(),
        "data": URL_SAFE_NO_PAD.encode(bytes)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_offers_require_current_scope_and_expire() {
        let scope = Scope {
            owner: "owner".into(),
            device: "phone".into(),
            membership: 4,
            revision: 6,
            folder: "shared".into(),
        };
        let location = Location {
            session: 8,
            before: Some("cursor".into()),
            history_allowed: true,
            message: "image-only".into(),
            image: 3,
        };
        let mut pictures = Pictures::default();
        let id = pictures.offer(0, &scope, location.clone()).unwrap();
        assert_eq!(id.len(), 43);
        assert_eq!(
            pictures.offer(1, &scope, location.clone()).as_deref(),
            Some(id.as_str())
        );
        assert!(pictures.locate(1, &scope, 8, &id) == Some(location.clone()));
        assert!(pictures.locate(1, &scope, 9, &id).is_none());
        for mismatched in [
            Scope {
                owner: "other".into(),
                ..scope.clone()
            },
            Scope {
                device: "other".into(),
                ..scope.clone()
            },
            Scope {
                membership: 5,
                ..scope.clone()
            },
            Scope {
                revision: 7,
                ..scope.clone()
            },
            Scope {
                folder: "other".into(),
                ..scope.clone()
            },
        ] {
            assert!(pictures.locate(1, &mismatched, 8, &id).is_none());
        }
        assert!(pictures.locate(LIFETIME, &scope, 8, &id).is_none());
        let replacement = pictures.offer(LIFETIME, &scope, location).unwrap();
        assert_ne!(replacement, id);
        pictures.clear("phone");
        assert!(pictures.locate(LIFETIME, &scope, 8, &replacement).is_none());
    }

    #[test]
    fn photo_offsets_are_aligned_and_chunks_fit_the_legacy_response() {
        let image = SharedImage {
            content_type: "image/png",
            bytes: vec![7; CHUNK + 3],
        };
        let first = encode_chunk(&image, 0).unwrap();
        assert_eq!(first["type"], "image/png");
        assert_eq!(first["size"], CHUNK + 3);
        assert_eq!(first["data"].as_str().unwrap().len(), 128 * 1024);
        assert_eq!(encode_chunk(&image, CHUNK).unwrap()["data"], "BwcH");
        assert!(encode_chunk(&image, 1).is_none());
        assert!(encode_chunk(&image, 2 * CHUNK).is_none());
    }
}
