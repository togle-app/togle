use super::MAX_BYTES;
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Context, Result, anyhow, ensure};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use zeroize::Zeroizing;

const MAX_BLOCK: usize = 393_216;
const TAG: usize = 16;
const HEADER: usize = 8;
const FRAME: usize = 16;

#[derive(Clone)]
pub struct Key(Zeroizing<[u8; 32]>);

impl Key {
    pub fn temporary() -> Result<Self> {
        let mut key = Zeroizing::new([0; 32]);
        getrandom::fill(key.as_mut()).map_err(|_| anyhow!("Could not generate an audio key"))?;
        Ok(Self(key))
    }

    pub fn load(root: &Path, create: bool) -> Result<Self> {
        let root = root.canonicalize()?;
        let name = root
            .to_str()
            .context("Choose a Unicode Native Dev data directory")?;
        let entry = keyring::Entry::new("app.togle.native.dev.meeting-audio", name)
            .map_err(|_| anyhow!("Could not open the audio key in the system credential store"))?;
        let key = match entry.get_secret() {
            Ok(data) => {
                let data = Zeroizing::new(data);
                Zeroizing::new(
                    data.as_slice()
                        .try_into()
                        .map_err(|_| anyhow!("The audio key is invalid"))?,
                )
            }
            Err(keyring::Error::NoEntry) if create && !root.join("meeting-audio").exists() => {
                let mut key = Zeroizing::new([0; 32]);
                getrandom::fill(key.as_mut())
                    .map_err(|_| anyhow!("Could not generate an audio key"))?;
                entry
                    .set_secret(key.as_ref())
                    .map_err(|_| anyhow!("Could not save the audio key"))?;
                key
            }
            Err(_) => {
                return Err(anyhow!(
                    "Could not open the audio key. Restore it to read existing recordings."
                ));
            }
        };
        Ok(Self(key))
    }

    pub fn seal(
        &self,
        mut file: impl Write,
        scope: Scope,
        block: u32,
        plaintext: &[u8],
    ) -> Result<()> {
        ensure!(
            plaintext.len() <= MAX_BLOCK,
            "The recording block is too large"
        );
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).map_err(|_| anyhow!("Could not protect the recording"))?;
        let cipher = Aes256Gcm::new(self.0.as_ref().into());
        let sealed = cipher
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: &scope.bytes(block),
                },
            )
            .map_err(|_| anyhow!("Could not protect the recording"))?;
        file.write_all(&(sealed.len() as u32).to_le_bytes())?;
        file.write_all(&nonce)?;
        file.write_all(&sealed)?;
        Ok(())
    }

    pub fn transcript(&self, file: File, meeting: u64, clip: u64) -> Result<String> {
        let bytes = file.metadata()?.len();
        let mut reader = BufReader::new(file);
        let scope = Scope {
            meeting,
            clip,
            rate: 0,
        };
        let (size, nonce) = frame(&mut reader)?;
        ensure!(bytes == (FRAME + size) as u64, "Incomplete transcript");
        let text = self.open(reader, scope, 0, size, nonce)?;
        Ok(String::from_utf8(text)?)
    }

    fn open(
        &self,
        mut file: impl Read,
        scope: Scope,
        block: u32,
        size: usize,
        nonce: [u8; 12],
    ) -> Result<Vec<u8>> {
        let mut data = vec![0; size];
        file.read_exact(&mut data)?;
        let cipher = Aes256Gcm::new(self.0.as_ref().into());
        cipher
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &data,
                    aad: &scope.bytes(block),
                },
            )
            .map_err(|_| anyhow!("Could not verify the recording data"))
    }
}

#[derive(Clone, Copy)]
pub struct Scope {
    pub meeting: u64,
    pub clip: u64,
    pub rate: u32,
}

impl Scope {
    fn bytes(self, block: u32) -> [u8; 28] {
        let mut data = [0; 28];
        data[..4].copy_from_slice(b"TMA1");
        data[4..12].copy_from_slice(&self.meeting.to_le_bytes());
        data[12..20].copy_from_slice(&self.clip.to_le_bytes());
        data[20..24].copy_from_slice(&self.rate.to_le_bytes());
        data[24..].copy_from_slice(&block.to_le_bytes());
        data
    }
}

pub fn header(file: &mut impl Write, rate: u32) -> Result<()> {
    file.write_all(b"TMA1")?;
    file.write_all(&rate.to_le_bytes())?;
    Ok(())
}

pub fn scan(
    file: File,
    mut scope: Scope,
    decode: Option<(&Key, &mut Vec<u8>)>,
) -> Result<(u32, u64)> {
    let mut decode = decode;
    let file_size = file.metadata()?.len();
    let mut file = BufReader::new(file);
    let mut header = [0; HEADER];
    file.read_exact(&mut header)?;
    scope.rate = u32::from_le_bytes(header[4..].try_into()?);
    ensure!(
        &header[..4] == b"TMA1" && (8_000..=192_000).contains(&scope.rate),
        "Invalid recording"
    );
    let mut offset = HEADER as u64;
    let mut total = 0;
    for block in 0..121 {
        if offset + FRAME as u64 > file_size {
            return Ok((scope.rate, total));
        }
        let (size, nonce) = frame(&mut file)?;
        offset += (FRAME + size) as u64;
        if offset > file_size {
            return Ok((scope.rate, total));
        }
        let data_bytes = size - TAG;
        total += data_bytes as u64;
        ensure!(
            data_bytes.is_multiple_of(2) && total <= MAX_BYTES,
            "Invalid recording size"
        );
        if let Some((key, target)) = decode.as_mut() {
            target.extend(key.open(&mut file, scope, block, size, nonce)?);
        } else {
            file.seek(SeekFrom::Current(size as i64))?;
        }
    }
    ensure!(offset == file_size, "Too many recording blocks");
    Ok((scope.rate, total))
}

fn frame(file: &mut impl Read) -> Result<(usize, [u8; 12])> {
    let mut header = [0; FRAME];
    file.read_exact(&mut header)?;
    let size = u32::from_le_bytes(header[..4].try_into()?) as usize;
    ensure!(
        (TAG..=MAX_BLOCK + TAG).contains(&size),
        "Invalid recording block"
    );
    Ok((size, header[4..].try_into()?))
}

#[cfg(test)]
pub fn fixture_key() -> Key {
    Key(Zeroizing::new([42; 32]))
}
