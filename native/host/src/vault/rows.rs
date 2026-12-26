//! Sealed entries of a list that has a file of its own.
use super::{Aes256Gcm, KeyInit, Nonce, Payload, Sealer};
use aes_gcm::aead::Aead;
use anyhow::{Result, anyhow, ensure};
use zeroize::Zeroizing;

const NONCE: usize = 12;

impl Sealer {
    /// Its name is part of the seal, so one entry never stands in for another.
    pub fn seal_entry(&self, name: &str, value: &[u8]) -> Result<Vec<u8>> {
        let mut entry = vec![0; NONCE];
        getrandom::fill(&mut entry).map_err(|_| anyhow!("Could not protect the record"))?;
        let nonce: [u8; NONCE] = entry[..].try_into()?;
        let what = Payload {
            msg: value,
            aad: name.as_bytes(),
        };
        let sealed = Aes256Gcm::new((&*self.0).into())
            .encrypt(&Nonce::from(nonce), what)
            .map_err(|_| anyhow!("Could not protect the record"))?;
        entry.extend(sealed);
        Ok(entry)
    }

    pub fn open_entry(&self, name: &str, entry: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        ensure!(entry.len() > NONCE, "Could not verify the saved record");
        let (nonce, sealed) = entry.split_at(NONCE);
        let nonce: [u8; NONCE] = nonce.try_into()?;
        let what = Payload {
            msg: sealed,
            aad: name.as_bytes(),
        };
        Aes256Gcm::new((&*self.0).into())
            .decrypt(&Nonce::from(nonce), what)
            .map(Zeroizing::new)
            .map_err(|_| anyhow!("Could not verify the saved record"))
    }
}
