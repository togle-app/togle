//! Pairing-specific operations backed by the shared device vault.
use super::Connection;
pub(crate) use crate::vault::{Record, Vault};
use anyhow::{Result, anyhow, ensure};
use sha2::Sha256;
use std::path::Path;
use zeroize::Zeroizing;

/// The records of the Togle service that this host uses.
pub(super) fn open(root: &Path) -> Result<Vault> {
    match Connection::configured() {
        Some(connection) => Vault::of(root, &connection.service()),
        None => Vault::new(root),
    }
}

impl Vault {
    pub fn paired_conversation_id(&self, material: &[u8]) -> Result<String> {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        use hmac::Mac;

        let key = match self.read(Record::PairedConversationKey)? {
            Some(encoded) => Zeroizing::new(URL_SAFE_NO_PAD.decode(encoded.as_bytes())?),
            None => {
                let mut key = Zeroizing::new(vec![0; 32]);
                getrandom::fill(&mut key)
                    .map_err(|_| anyhow!("Could not identify paired conversations"))?;
                self.save(
                    Record::PairedConversationKey,
                    &Zeroizing::new(URL_SAFE_NO_PAD.encode(&*key)),
                )?;
                key
            }
        };
        ensure!(key.len() == 32, "The paired conversation key is invalid");
        let mut tag = <hmac::Hmac<Sha256> as Mac>::new_from_slice(&key)
            .map_err(|_| anyhow!("The paired conversation key is invalid"))?;
        tag.update(b"togle-native-paired-chat-id-v1\0");
        tag.update(material);
        Ok(format!("{:x}", tag.finalize().into_bytes()))
    }
}

#[cfg(test)]
mod tests;
