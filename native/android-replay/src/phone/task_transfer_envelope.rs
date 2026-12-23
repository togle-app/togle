//! Interoperates with mobile/src/task-transfer.ts. The private key stays in
//! the destination app for one request. A response contains only ciphertext.
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ml_kem::{
    MlKem768,
    kem::{Decapsulate, Kem as _, KeyExport},
    ml_kem_768::{Ciphertext, DecapsulationKey},
};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const LIFETIME: u64 = 10 * 60 * 1000;
const MAX_PLAIN: usize = 128 * 1024;

pub(super) struct Request {
    secret: DecapsulationKey,
    pub text: String,
    pub code: String,
    pub until: u64,
}

impl Request {
    pub fn new(owner: (&str, &str), now: u64) -> Self {
        Self::with_key(owner, now, MlKem768::generate_keypair().0)
    }

    fn with_key((scope, user): (&str, &str), now: u64, secret: DecapsulationKey) -> Self {
        let until = now.saturating_add(LIFETIME);
        let public = STANDARD.encode(secret.encapsulation_key().to_bytes());
        let header = format!("togle-task-request:v1:{until}:{public}");
        let hash = Sha256::digest(format!("{header}\0{scope}\0{user}").as_bytes());
        let tag = format!("{hash:x}");
        Self {
            secret,
            text: format!("{header}:{tag}"),
            code: format!("{} {}", &tag[..4], &tag[4..8]).to_ascii_uppercase(),
            until,
        }
    }

    pub fn open(&self, text: &str, now: u64) -> Option<Zeroizing<Vec<u8>>> {
        if now >= self.until || self.until - now > LIFETIME || text.len() > 180_000 {
            return None;
        }
        let mut parts = text.strip_prefix("togle-tasks:v1:")?.split(':');
        let bytes = STANDARD.decode(parts.next()?).ok()?;
        let ciphertext: &Ciphertext = bytes.as_slice().try_into().ok()?;
        let nonce: [u8; 12] = STANDARD.decode(parts.next()?).ok()?.try_into().ok()?;
        let sealed = STANDARD.decode(parts.next()?).ok()?;
        if parts.next().is_some() || sealed.len() > MAX_PLAIN + 16 {
            return None;
        }
        let key = Zeroizing::new(<[u8; 32]>::from(self.secret.decapsulate(ciphertext)));
        let plain = Aes256Gcm::new((&*key).into())
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &sealed,
                    aad: self.text.as_bytes(),
                },
            )
            .ok()?;
        Some(Zeroizing::new(plain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The mobile Todo export test reproduces this response with a public test seed.
    const FIXTURE: &str = include_str!("task_transfer_fixture.txt");
    const START: u64 = 1_700_000_000_000;
    const SERVICE: &str = "native-dev|https://account.invalid|wss://relay.invalid/v1";

    fn request(user: &str) -> Request {
        let key = DecapsulationKey::from_seed([42u8; 64].into());
        Request::with_key((SERVICE, user), START, key)
    }

    #[test]
    fn decrypts_exactly_the_fields_exported_by_the_previous_phone_app() {
        let request = request("user-a");
        assert_eq!(request.code, "D913 BF1A");
        assert!(!request.text.contains("user-a"));
        let plain = request.open(FIXTURE.trim(), START + 1).unwrap();
        let expected = r#"[{"id":"a","title":"Review 📱","done":false,"session":"remote:device:session:7"},{"id":"b","title":"Confirm","done":true}]"#;
        assert!(plain.as_slice() == expected.as_bytes());
    }

    #[test]
    fn rejects_expired_wrong_owner_wrong_key_and_damaged_responses() {
        let text = FIXTURE.trim();
        let own = request("user-a");
        assert!(own.open(text, START + LIFETIME).is_none());
        assert!(own.open(text, START - 1).is_none());
        assert!(request("user-b").open(text, START).is_none());
        assert!(
            Request::new((SERVICE, "user-a"), START)
                .open(text, START)
                .is_none()
        );
        let mut damaged = text.to_owned();
        let pos = text.rfind(':').unwrap() + 1;
        damaged.replace_range(
            pos..pos + 1,
            if text[pos..].starts_with('A') {
                "B"
            } else {
                "A"
            },
        );
        assert!(own.open(&damaged, START).is_none());
        assert!(own.open(&format!("{text}:extra"), START).is_none());
        assert!(own.open(&"x".repeat(180_001), START).is_none());
    }
}
