mod kem;

use crate::{DeviceKeys, Identity};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use snow::{Builder, HandshakeState, params::NoiseParams};
use zeroize::Zeroizing;

const NAME: &str = "Noise_KKhfs_25519+MLKEM768_AESGCM_SHA256";
const OFFER_BYTES: usize = 1248;
const ANSWER_BYTES: usize = 1152;
const RECORD_MAX: usize = 180_000;
const SEQUENCE_MAX: u32 = 0x7fff_ffff;
const WINDOW: usize = 512;

pub struct PeerContext<'a> {
    pub group: &'a str,
    pub initiator_token: &'a str,
    pub responder_token: &'a str,
}

pub struct PendingHandshake {
    handshake: HandshakeState,
    from: String,
    to: String,
}

impl PendingHandshake {
    pub fn offer(
        identity: &Identity,
        pinned_peer: &DeviceKeys,
        context: PeerContext<'_>,
    ) -> Result<(Self, String)> {
        let mut state = Self::start(identity, pinned_peer, context, true)?;
        let mut message = [0; OFFER_BYTES];
        ensure!(
            state.handshake.write_message(&[], &mut message)? == OFFER_BYTES,
            "Invalid outbound device offer length"
        );
        Ok((state, URL_SAFE_NO_PAD.encode(message)))
    }

    pub fn answer(
        identity: &Identity,
        pinned_peer: &DeviceKeys,
        context: PeerContext<'_>,
        offer: &str,
    ) -> Result<(PeerChannel, String)> {
        let mut state = Self::start(identity, pinned_peer, context, false)?;
        state.read::<OFFER_BYTES>(offer)?;
        let mut answer = [0; ANSWER_BYTES];
        ensure!(
            state.handshake.write_message(&[], &mut answer)? == ANSWER_BYTES,
            "Invalid outbound device answer length"
        );
        Ok((state.channel(false)?, URL_SAFE_NO_PAD.encode(answer)))
    }

    pub fn finish(mut self, answer: &str) -> Result<PeerChannel> {
        self.read::<ANSWER_BYTES>(answer)?;
        self.channel(true)
    }

    fn start(
        identity: &Identity,
        peer: &DeviceKeys,
        context: PeerContext<'_>,
        initiator: bool,
    ) -> Result<Self> {
        let local = identity.public_keys();
        ensure!(
            peer.device != local.device,
            "A device cannot pair with itself"
        );
        ensure!(
            token(context.initiator_token)
                && token(context.responder_token)
                && !context.group.is_empty()
                && context.group.len() <= 128,
            "Invalid device connection context"
        );
        let (first, second) = if initiator {
            (&local.device, &peer.device)
        } else {
            (&peer.device, &local.device)
        };
        let prologue = serde_json::to_vec(&[
            "togle-reach-noise-v1",
            context.group,
            first,
            second,
            context.initiator_token,
            context.responder_token,
        ])?;
        // Snow's selector only names Kyber1024. Use its HFS token ordering with a
        // resolver that supplies ML-KEM-768 and bind the existing name into the transcript.
        let mut params: NoiseParams = "Noise_KKhfs_25519+Kyber1024_AESGCM_SHA256".parse()?;
        params.name = NAME.into();
        let local_key = identity.agreement_secret();
        let remote_key = peer.agreement_bytes()?;
        let builder = Builder::with_resolver(params, Box::new(kem::Resolver))
            .prologue(&prologue)?
            .local_private_key(local_key.as_ref())?
            .remote_public_key(&remote_key)?;
        let handshake = if initiator {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };
        Ok(Self {
            handshake,
            from: local.device,
            to: peer.device.clone(),
        })
    }

    fn read<const N: usize>(&mut self, message: &str) -> Result<()> {
        ensure!(
            message.len() == (N * 4).div_ceil(3),
            "Invalid device handshake length"
        );
        let decoded: [u8; N] = URL_SAFE_NO_PAD
            .decode(message)?
            .try_into()
            .map_err(|_| anyhow!("Invalid device handshake"))?;
        let mut payload = [0; 1];
        ensure!(
            self.handshake.read_message(&decoded, &mut payload)? == 0,
            "Unexpected device handshake payload"
        );
        Ok(())
    }

    fn channel(mut self, initiator: bool) -> Result<PeerChannel> {
        ensure!(
            self.handshake.is_handshake_finished(),
            "Device handshake is incomplete"
        );
        let transcript: [u8; 32] = self.handshake.get_handshake_hash().try_into()?;
        let (first, second) = self.handshake.dangerously_get_raw_split();
        let (first, second) = (Zeroizing::new(first), Zeroizing::new(second));
        let (send, receive) = if initiator {
            (first, second)
        } else {
            (second, first)
        };
        Ok(PeerChannel {
            id: URL_SAFE_NO_PAD.encode(&transcript[..12]),
            from: self.from,
            to: self.to,
            send: record_cipher(&send, &transcript)?,
            receive: record_cipher(&receive, &transcript)?,
            received: [0; WINDOW],
            sequence: 0,
            latest: 0,
        })
    }
}

#[derive(Serialize, Deserialize)]
pub struct EncryptedBox {
    pub from: String,
    pub to: String,
    pub nonce: String,
    #[serde(rename = "box")]
    pub ciphertext: String,
}

pub struct PeerChannel {
    id: String,
    from: String,
    to: String,
    send: Aes256Gcm,
    receive: Aes256Gcm,
    received: [u32; WINDOW],
    sequence: u32,
    latest: u32,
}

impl PeerChannel {
    pub(crate) fn accepts(&self, packet: &EncryptedBox) -> bool {
        packet.from == self.to && packet.to == self.from && packet.ciphertext.starts_with(&self.id)
    }

    pub fn seal(&mut self, bytes: &[u8]) -> Result<EncryptedBox> {
        ensure!(
            bytes.len() <= RECORD_MAX && self.sequence < SEQUENCE_MAX,
            "Device record is too large or needs a fresh connection"
        );
        self.sequence += 1;
        let mut nonce = [0; 12];
        nonce[8..].copy_from_slice(&self.sequence.to_be_bytes());
        let encrypted = self
            .send
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: bytes,
                    aad: self.aad(&self.from, &self.to).as_bytes(),
                },
            )
            .map_err(|_| anyhow!("Could not seal the device message"))?;
        Ok(EncryptedBox {
            from: self.from.clone(),
            to: self.to.clone(),
            nonce: URL_SAFE_NO_PAD.encode(nonce),
            ciphertext: format!("{}{}", self.id, URL_SAFE_NO_PAD.encode(encrypted)),
        })
    }

    pub fn open(&mut self, packet: EncryptedBox) -> Result<Vec<u8>> {
        ensure!(
            packet.from == self.to && packet.to == self.from && packet.nonce.len() == 16,
            "This box is for a different device"
        );
        let ciphertext = packet
            .ciphertext
            .strip_prefix(&self.id)
            .context("This box is for a different device connection")?;
        ensure!(
            ciphertext.len() <= ((RECORD_MAX + 16) * 4).div_ceil(3),
            "Device record is too large"
        );
        let nonce: [u8; 12] = URL_SAFE_NO_PAD
            .decode(packet.nonce)?
            .try_into()
            .map_err(|_| anyhow!("Invalid device message nonce"))?;
        let sequence = u32::from_be_bytes(nonce[8..].try_into()?);
        let slot = sequence as usize % WINDOW;
        ensure!(
            nonce[..8] == [0; 8]
                && sequence > self.latest.saturating_sub(WINDOW as u32)
                && sequence <= SEQUENCE_MAX
                && self.received[slot] != sequence,
            "This device message is outside the receive window or already arrived"
        );
        let plaintext = self
            .receive
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &URL_SAFE_NO_PAD.decode(ciphertext)?,
                    aad: self.aad(&self.to, &self.from).as_bytes(),
                },
            )
            .map_err(|_| anyhow!("Could not verify the device message"))?;
        self.latest = self.latest.max(sequence);
        self.received[slot] = sequence;
        Ok(plaintext)
    }

    fn aad(&self, from: &str, to: &str) -> String {
        format!("togle-reach-record-v1|{}|{from}|{to}", self.id)
    }
}

fn record_cipher(secret: &[u8; 32], transcript: &[u8]) -> Result<Aes256Gcm> {
    let mut key = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(Some(transcript), secret)
        .expand(b"togle-reach-record-key-v1", key.as_mut())
        .map_err(|_| anyhow!("Could not prepare the device record key"))?;
    Ok(Aes256Gcm::new((&*key).into()))
}

fn token(value: &str) -> bool {
    value.len() == 22
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_exchange_gives_both_devices_the_same_scoped_channel() -> Result<()> {
        let first = Identity::generate()?;
        let second = Identity::generate()?;
        let context = || PeerContext {
            group: "fixture",
            initiator_token: "AAAAAAAAAAAAAAAAAAAAAA",
            responder_token: "BBBBBBBBBBBBBBBBBBBBBA",
        };
        let (pending, offer) = PendingHandshake::offer(&first, &second.public_keys(), context())?;
        let (mut second_channel, answer) =
            PendingHandshake::answer(&second, &first.public_keys(), context(), &offer)?;
        let mut first_channel = pending.finish(&answer)?;
        let one = first_channel.seal(b"first")?;
        let two = first_channel.seal(b"second")?;
        let saved = serde_json::to_vec(&one)?;
        assert_eq!(second_channel.open(two)?, b"second");
        assert_eq!(second_channel.open(one)?, b"first");
        assert!(
            second_channel
                .open(serde_json::from_slice(&saved)?)
                .is_err()
        );
        assert_eq!(
            first_channel.open(second_channel.seal(b"return")?)?,
            b"return"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires Git, Node and the installed npm packages"]
    fn opens_a_record_from_the_apps_before_the_rust_version() -> Result<()> {
        let first = Identity::fixture(9);
        let second = Identity::fixture(23);
        let context = PeerContext {
            group: "fixture",
            initiator_token: "AAAAAAAAAAAAAAAAAAAAAA",
            responder_token: "BBBBBBBBBBBBBBBBBBBBBA",
        };
        let (pending, offer) = PendingHandshake::offer(&first, &second.public_keys(), context)?;
        let program = r#"
            import { hkdfSync } from 'node:crypto';
            import { execFileSync } from 'node:child_process';
            import { transformSync } from 'rolldown/utils';
            // The last commit that has the earlier apps.
            const source = execFileSync('git', ['show', '67b3c08d0bf302d68001daef4fb05dea792489ae:src/shared/noise.ts'], { encoding: 'utf8' })
                .replace('@noble/post-quantum/ml-kem.js', import.meta.resolve('@noble/post-quantum/ml-kem.js'));
            const { code: compiled } = transformSync('noise.ts', source);
            const { answerHybridNoise, noiseIdentity, noiseEncrypt } =
                await import('data:text/javascript;base64,' + Buffer.from(compiled).toString('base64'));
            const [local, remote, remoteAgreement, agree, flight] = process.argv.slice(1);
            const agreeKey = Buffer.concat([
                Buffer.from('302e020100300506032b656e04220420', 'hex'), Buffer.alloc(32, 23)
            ]).toString('base64url');
            const prologue = Buffer.from(JSON.stringify([
                'togle-reach-noise-v1', 'fixture', remote, local,
                'AAAAAAAAAAAAAAAAAAAAAA', 'BBBBBBBBBBBBBBBBBBBBBA'
            ]));
            const answer = answerHybridNoise(noiseIdentity({ agree, agreeKey }),
                Buffer.from(remoteAgreement, 'base64url'), prologue, Buffer.from(flight, 'base64url'));
            const session = Buffer.from(answer.keys.hash.subarray(0, 12)).toString('base64url');
            const key = Buffer.from(hkdfSync('sha256', answer.keys.send, answer.keys.hash, 'togle-reach-record-key-v1', 32));
            const nonce = Buffer.alloc(12);
            nonce.writeUInt32BE(1, 8);
            const bytes = noiseEncrypt(key, nonce,
                Buffer.from(['togle-reach-record-v1', session, local, remote].join('|')), Buffer.from('fixture'));
            console.log(JSON.stringify({
                answer: Buffer.from(answer.message).toString('base64url'),
                record: { from: local, to: remote, nonce: nonce.toString('base64url'),
                    box: session + bytes.toString('base64url') }
            }));
        "#;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let output = std::process::Command::new("node")
            .current_dir(root)
            .args(["--input-type=module", "-e", program])
            .args([
                second.public_keys().device,
                first.public_keys().device,
                first.public_keys().agree,
                second.public_keys().agree,
                offer,
            ])
            .output()?;
        ensure!(
            output.status.success(),
            "The earlier responder failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        #[derive(Deserialize)]
        struct Response {
            answer: String,
            record: EncryptedBox,
        }
        let response: Response = serde_json::from_slice(&output.stdout)?;
        let mut channel = pending.finish(&response.answer)?;
        assert_eq!(channel.open(response.record)?, b"fixture");
        Ok(())
    }
}
