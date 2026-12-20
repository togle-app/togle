use crate::DeviceKind;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

const HELLO_PURPOSE: &str = "togle-courier-hello";
const DEVICE_DOMAIN: &[u8] = b"togle-reach-device-v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceKeys {
    pub device: String,
    pub sign: String,
    pub agree: String,
}

pub struct Identity {
    signing: SigningKey,
    agreement: StaticSecret,
}

#[derive(Serialize)]
pub struct RelayHello {
    t: &'static str,
    v: u8,
    #[serde(flatten)]
    keys: DeviceKeys,
    kind: DeviceKind,
}

#[derive(Serialize)]
pub struct RelayProof {
    t: &'static str,
    pub signature: String,
}

#[derive(Serialize)]
struct Challenge<'a> {
    device: &'a str,
    nonce: &'a str,
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let mut signing = Zeroizing::new([0; 32]);
        let mut agreement = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *signing)
            .map_err(|_| anyhow::anyhow!("Could not generate device keys"))?;
        getrandom::fill(&mut *agreement)
            .map_err(|_| anyhow::anyhow!("Could not generate device keys"))?;
        Ok(Self {
            signing: SigningKey::from_bytes(&signing),
            agreement: StaticSecret::from(*agreement),
        })
    }

    pub fn public_keys(&self) -> DeviceKeys {
        let sign = self.signing.verifying_key().to_bytes();
        let agree = PublicKey::from(&self.agreement).to_bytes();
        DeviceKeys {
            device: device_id(&sign, &agree),
            sign: URL_SAFE_NO_PAD.encode(sign),
            agree: URL_SAFE_NO_PAD.encode(agree),
        }
    }

    pub fn hello(&self, kind: DeviceKind) -> RelayHello {
        RelayHello {
            t: "hello",
            v: 1,
            keys: self.public_keys(),
            kind,
        }
    }

    pub fn prove(&self, nonce: &str) -> Result<RelayProof> {
        let keys = self.public_keys();
        let message = challenge_text(&keys.device, nonce)?;
        Ok(RelayProof {
            t: "prove",
            signature: self.sign_text(&message),
        })
    }

    pub(crate) fn sign_text(&self, message: &str) -> String {
        URL_SAFE_NO_PAD.encode(self.signing.sign(message.as_bytes()).to_bytes())
    }

    pub(crate) fn agreement_secret(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.agreement.to_bytes())
    }

    pub(crate) fn signing_secret(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.signing.to_bytes())
    }

    pub(crate) fn from_secret(signing: &[u8; 32], agreement: &[u8; 32]) -> Self {
        Self {
            signing: SigningKey::from_bytes(signing),
            agreement: StaticSecret::from(*agreement),
        }
    }

    #[cfg(test)]
    pub(crate) fn fixture(byte: u8) -> Self {
        Self {
            signing: SigningKey::from_bytes(&[byte; 32]),
            agreement: StaticSecret::from([byte; 32]),
        }
    }
}

impl DeviceKeys {
    pub(crate) fn agreement_bytes(&self) -> Result<[u8; 32]> {
        self.verify_id()?;
        key_bytes(&self.agree)
    }
    pub(crate) fn verify_id(&self) -> Result<()> {
        let sign = key_bytes(&self.sign)?;
        let agree = key_bytes(&self.agree)?;
        ensure!(
            device_id(&sign, &agree) == self.device,
            "Device ID does not match its public keys"
        );
        Ok(())
    }

    pub(crate) fn verify_text(&self, text: &str, signature: &str) -> Result<()> {
        self.verify_id()?;
        verify_signature(&self.sign, text, signature)
    }
}

pub(crate) fn verify_signature(key: &str, text: &str, signature: &str) -> Result<()> {
    let verifying =
        VerifyingKey::from_bytes(&key_bytes(key)?).context("Invalid device signing key")?;
    ensure!(signature.len() == 86, "Invalid device proof length");
    let raw = URL_SAFE_NO_PAD.decode(signature)?;
    verifying
        .verify_strict(text.as_bytes(), &Signature::from_slice(&raw)?)
        .context("Invalid relay proof")
}

pub fn verify_relay_proof(keys: &DeviceKeys, nonce: &str, signature: &str) -> Result<()> {
    let text = challenge_text(&keys.device, nonce)?;
    keys.verify_text(&text, signature)
}

fn key_bytes(value: &str) -> Result<[u8; 32]> {
    ensure!(value.len() == 43, "Invalid device public key length");
    URL_SAFE_NO_PAD
        .decode(value)?
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid device public key"))
}

fn device_id(sign: &[u8; 32], agree: &[u8; 32]) -> String {
    let mut hash = Sha256::new();
    hash.update(DEVICE_DOMAIN);
    hash.update(sign);
    hash.update(agree);
    URL_SAFE_NO_PAD.encode(&hash.finalize()[..16])
}

fn challenge_text(device: &str, nonce: &str) -> Result<String> {
    ensure!(
        (16..=128).contains(&nonce.len())
            && nonce
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
        "The relay challenge is invalid"
    );
    Ok(format!(
        "{HELLO_PURPOSE}\n{}",
        serde_json::to_string(&Challenge { device, nonce })?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_proof_is_bound_to_the_challenge_and_device_keys() {
        let device = Identity::generate().unwrap();
        let keys = device.public_keys();
        let nonce = "some_synthetic_courier_challenge";
        let proof = device.prove(nonce).unwrap();
        verify_relay_proof(&keys, nonce, &proof.signature).unwrap();
        assert!(
            verify_relay_proof(&keys, "different_courier_challenge", &proof.signature).is_err()
        );
        assert!(
            verify_relay_proof(
                &Identity::generate().unwrap().public_keys(),
                nonce,
                &proof.signature
            )
            .is_err()
        );
        assert_eq!(
            serde_json::to_value(device.hello(DeviceKind::Server)).unwrap()["t"],
            "hello"
        );
    }
}
