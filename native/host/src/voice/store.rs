use super::MAX_BYTES;
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Context, Result, anyhow, ensure};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const MAX_BLOCK: usize = 393_216;
const TAG: usize = 16;
const HEADER: usize = 8;
const FRAME: usize = 16;
/// What sealing adds to a text.
pub const SEALED: u64 = (FRAME + TAG) as u64;

/// Files sealed with the audio key, besides the recordings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sealed {
    Words = 1,
    History = 2,
}

impl Sealed {
    pub fn path(self, root: &Path) -> PathBuf {
        root.join(match self {
            Self::Words => "voice-words.sealed",
            Self::History => "voice-history.sealed",
        })
    }

    fn scope(self) -> Scope {
        // Recordings belong to a meeting, and meetings count from 1.
        Scope {
            meeting: 0,
            clip: self as u64,
            rate: 0,
        }
    }
}

/// Whether something would become unreadable with a new key.
fn sealed_data(root: &Path) -> bool {
    root.join("meeting-audio").exists()
        || Sealed::Words.path(root).exists()
        || Sealed::History.path(root).exists()
}

#[derive(Clone)]
pub struct Key(Zeroizing<[u8; 32]>);

impl Key {
    #[cfg(test)]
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
            #[cfg(windows)]
            Err(keyring::Error::NoEntry) if windows::kept(&root) => windows::read(&root)?,
            Err(keyring::Error::NoEntry) if create && !sealed_data(&root) => {
                let mut key = Zeroizing::new([0; 32]);
                getrandom::fill(key.as_mut())
                    .map_err(|_| anyhow!("Could not generate an audio key"))?;
                if entry.set_secret(key.as_ref()).is_err() {
                    // Credential Manager takes only so many entries.
                    #[cfg(windows)]
                    windows::write(&root, &key)?;
                    #[cfg(not(windows))]
                    return Err(anyhow!("Could not save the audio key"));
                }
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

    pub fn seal_all(&self, what: Sealed, plain: &[u8]) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(plain.len() + 256);
        for (block, part) in plain.chunks(MAX_BLOCK).enumerate() {
            self.seal(&mut bytes, what.scope(), u32::try_from(block)?, part)?;
        }
        Ok(bytes)
    }

    pub fn open_all(&self, what: Sealed, mut bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let mut plain = Zeroizing::new(Vec::with_capacity(bytes.len()));
        for block in 0.. {
            if bytes.is_empty() {
                break;
            }
            let (size, nonce) = frame(&mut bytes)?;
            plain.extend(self.open(&mut bytes, what.scope(), block, size, nonce)?);
        }
        Ok(plain)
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

/// How much sound a recording has, without reading all of its blocks. The
/// recorder writes every block with the same size, and only the last one can
/// be shorter.
pub fn length(mut file: File, scope: Scope) -> Result<(u32, u64)> {
    let size = file.metadata()?.len();
    let mut header = [0; HEADER];
    file.read_exact(&mut header)?;
    let rate = u32::from_le_bytes(header[4..].try_into()?);
    let mut at = |offset: u64| -> Result<u64> {
        file.seek(SeekFrom::Start(offset))?;
        Ok(frame(&mut file)?.0 as u64 + FRAME as u64)
    };
    let regular = |at: &mut dyn FnMut(u64) -> Result<u64>| -> Result<Option<u64>> {
        let start = HEADER as u64;
        if size < start + FRAME as u64 {
            return Ok(None);
        }
        let block = at(start)?;
        let (blocks, rest) = ((size - start) / block, (size - start) % block);
        if blocks == 0 || at(start + (blocks - 1) * block)? != block {
            return Ok(None);
        }
        let mut sound = blocks * (block - SEALED);
        if rest >= FRAME as u64 {
            let last = at(start + blocks * block)?;
            if last < rest {
                return Ok(None);
            }
            // A crash can leave a block without its end.
            sound += if last == rest { last - SEALED } else { 0 };
        }
        let whole = blocks + u64::from(rest > 0) <= 121 && sound <= MAX_BYTES;
        Ok((whole && sound.is_multiple_of(2)).then_some(sound))
    };
    let known = &header[..4] == b"TMA1" && (8_000..=192_000).contains(&rate);
    if known && let Ok(Some(sound)) = regular(&mut at) {
        return Ok((rate, sound));
    }
    file.seek(SeekFrom::Start(0))?;
    scan(file, scope, None)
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

/// The key in a file that only this Windows account can open.
#[cfg(windows)]
mod windows {
    use anyhow::{Context, Result, anyhow, ensure};
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use zeroize::{Zeroize, Zeroizing};

    const FILE: &str = "audio-key.protected";

    pub fn kept(root: &Path) -> bool {
        root.join(FILE).is_file()
    }

    pub fn write(root: &Path, key: &[u8; 32]) -> Result<()> {
        use std::io::Write;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&convert(key, true)?)?;
        file.as_file().sync_all()?;
        file.persist(root.join(FILE))?;
        Ok(())
    }

    pub fn read(root: &Path) -> Result<Zeroizing<[u8; 32]>> {
        let bytes = std::fs::read(root.join(FILE))?;
        ensure!(bytes.len() < 4_096, "The audio key is invalid");
        let key = convert(&bytes, false)?;
        Ok(Zeroizing::new(
            key.as_slice()
                .try_into()
                .map_err(|_| anyhow!("The audio key is invalid"))?,
        ))
    }

    fn convert(bytes: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(bytes.len())?,
            pbData: bytes.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        let silent = CRYPTPROTECT_UI_FORBIDDEN;
        unsafe {
            let done = if protect {
                CryptProtectData(&input, null(), null(), null(), null(), silent, &mut output)
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    silent,
                    &mut output,
                )
            };
            (done != 0 && !output.pbData.is_null())
                .then_some(())
                .context("Windows could not protect the audio key")?;
            let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let copy = Zeroizing::new(bytes.to_vec());
            bytes.zeroize();
            LocalFree(output.pbData.cast());
            Ok(copy)
        }
    }

    #[test]
    fn a_key_that_credential_manager_refused_is_kept_in_a_protected_file() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let key = [7; 32];
        assert!(!kept(folder.path()));
        write(folder.path(), &key)?;
        assert!(kept(folder.path()));
        let bytes = std::fs::read(folder.path().join(FILE))?;
        assert!(!bytes.windows(8).any(|part| part == [7; 8]));
        assert_eq!(*read(folder.path())?, key);
        Ok(())
    }
}

#[cfg(test)]
pub fn fixture_key() -> Key {
    Key(Zeroizing::new([42; 32]))
}
