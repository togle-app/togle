//! Wire-compatible CPace exchange for Togle v2 invitations.

use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use curve25519_dalek::{
    ristretto::{CompressedRistretto, RistrettoPoint},
    scalar::Scalar,
    traits::IsIdentity,
};
use hash2curve::{ExpandMsg, ExpandMsgXmd, Expander};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256, Sha512};
use std::num::NonZeroU16;
use typenum::U16;
use zeroize::Zeroizing;

const DSI: &[u8] = b"togle-reach-cpace-v1";
const DST: &[u8] = b"togle-reach-cpace-generator-v1";

pub struct Invitation {
    room: Zeroizing<String>,
    secret: Zeroizing<[u8; 64]>,
}

impl Invitation {
    pub fn parse(code: &str) -> Result<Self> {
        let code = code
            .trim()
            .strip_prefix("togle-pair:v2:")
            .context("Use a Togle v2 invitation")?;
        let (room, secret) = code
            .split_once(':')
            .context("The invitation is incomplete")?;
        let (payload, signature) = room
            .split_once('.')
            .context("The room invitation is incomplete")?;
        ensure!(
            (1..=930).contains(&payload.len())
                && signature.len() == 86
                && payload
                    .bytes()
                    .chain(signature.bytes())
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)),
            "The room invitation is invalid"
        );
        ensure!(
            secret.len() == 64
                && secret
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte)),
            "The pairing secret is invalid"
        );
        Ok(Self {
            room: Zeroizing::new(room.into()),
            secret: Zeroizing::new(secret.as_bytes().try_into()?),
        })
    }

    pub fn room_token(&self) -> &str {
        &self.room
    }

    pub fn offer(self, session: &[u8], role: PairRole) -> Result<Offer> {
        let mut bytes = Zeroizing::new([0; 64]);
        getrandom::fill(bytes.as_mut())
            .map_err(|_| anyhow!("Could not start a private pairing exchange"))?;
        let scalar = Zeroizing::new(Scalar::from_bytes_mod_order_wide(&bytes));
        Offer::new(&self.secret, session, scalar, role)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PairRole {
    Initiator,
    Responder,
}

impl PairRole {
    fn label(self) -> &'static [u8] {
        match self {
            Self::Initiator => b"confirm-initiator",
            Self::Responder => b"confirm-responder",
        }
    }

    fn peer(self) -> Self {
        match self {
            Self::Initiator => Self::Responder,
            Self::Responder => Self::Initiator,
        }
    }
}

pub struct Offer {
    scalar: Zeroizing<Scalar>,
    share: [u8; 32],
    session: Vec<u8>,
    role: PairRole,
}

impl Offer {
    fn new(
        secret: &[u8; 64],
        session: &[u8],
        scalar: Zeroizing<Scalar>,
        role: PairRole,
    ) -> Result<Self> {
        ensure!(
            (16..=64).contains(&session.len()) && *scalar != Scalar::ZERO,
            "Invalid pairing session"
        );
        let context = Zeroizing::new(fields(&[DSI, secret, session]));
        let mut uniform = Zeroizing::new([0; 64]);
        let mut xmd = <ExpandMsgXmd<sha2_xmd::Sha512> as ExpandMsg<U16>>::expand_message(
            &[&context],
            &[DST],
            NonZeroU16::new(64).unwrap(),
        )?;
        ensure!(
            xmd.fill_bytes(uniform.as_mut())? == 64,
            "Could not prepare the pairing offer"
        );
        let generator = RistrettoPoint::from_uniform_bytes(&uniform);
        ensure!(!generator.is_identity(), "Invalid pairing generator");
        Ok(Self {
            share: (generator * *scalar).compress().to_bytes(),
            scalar,
            session: session.into(),
            role,
        })
    }

    pub fn share(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.share)
    }

    /// Consume the offer even if the other device sends an invalid share.
    pub fn receive(self, share: &str) -> Result<Confirmation> {
        let share = decode_share(share)?;
        let peer = CompressedRistretto(share)
            .decompress()
            .context("Invalid pairing share")?;
        ensure!(
            !peer.is_identity(),
            "The other device sent no pairing share"
        );
        let shared = Zeroizing::new((peer * *self.scalar).compress().to_bytes());
        let (first, second) = match self.role {
            PairRole::Initiator => (self.share, share),
            PairRole::Responder => (share, self.share),
        };
        let transcript = fields(&[DSI, &self.session, &first, &second]);
        let material = Zeroizing::new(fields(&[b"ISK", &transcript, shared.as_ref()]));
        let secret = Zeroizing::new(<[u8; 64]>::from(Sha512::digest(material.as_slice())));
        Ok(Confirmation {
            secret,
            transcript,
            role: self.role,
        })
    }
}

pub struct Confirmation {
    secret: Zeroizing<[u8; 64]>,
    transcript: Vec<u8>,
    role: PairRole,
}

impl Confirmation {
    pub fn proof(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.mac(self.role).finalize().into_bytes())
    }

    /// The pairing key is released only after verifying the other role's confirmation.
    pub fn receive(self, proof: &str) -> Result<Zeroizing<[u8; 32]>> {
        let proof = decode_share(proof)?;
        self.mac(self.role.peer())
            .verify_slice(&proof)
            .map_err(|_| anyhow!("The invitation did not match. Start with a fresh invitation."))?;
        Ok(Zeroizing::new(self.secret[..32].try_into()?))
    }

    fn mac(&self, role: PairRole) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.secret[32..]).expect("fixed-size key");
        mac.update(&fields(&[role.label(), &self.transcript]));
        mac
    }
}

fn fields(parts: &[&[u8]]) -> Vec<u8> {
    let mut encoded = Vec::new();
    for part in parts {
        encoded.extend_from_slice(&(part.len() as u16).to_be_bytes());
        encoded.extend_from_slice(part);
    }
    encoded
}

fn decode_share(value: &str) -> Result<[u8; 32]> {
    ensure!(value.len() == 43, "Invalid pairing field length");
    URL_SAFE_NO_PAD
        .decode(value)?
        .try_into()
        .map_err(|_| anyhow!("Invalid pairing field"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrees_with_the_existing_client_on_the_v2_exchange() -> Result<()> {
        // The expected frames were generated by the JS client's Noble-backed primitives
        // with fixed, disposable scalars. Live invitations use independent random scalars.
        let secret: [u8; 64] = b"AB".repeat(32).try_into().unwrap();
        let session = [17; 16];
        let first = Offer::new(
            &secret,
            &session,
            Zeroizing::new(Scalar::from(7u64)),
            PairRole::Initiator,
        )?;
        let second = Offer::new(
            &secret,
            &session,
            Zeroizing::new(Scalar::from(19u64)),
            PairRole::Responder,
        )?;
        let a = first.share();
        let b = second.share();
        assert_eq!(a, "TIuDFZmU8u7y2j1cAeZMiaioXoOWWwewT_rMVM5ct1I");
        assert_eq!(b, "pN0cWRH3wVAmeBv9AN3BUH-gmwGoeyAAGkslc2mPQw4");
        let first = first.receive(&b)?;
        let second = second.receive(&a)?;
        assert_eq!(first.proof(), "5-thRI96kcHRqbFOpfguedjDrEn-QTJ-l8jxn0ACFzs");
        assert_eq!(
            second.proof(),
            "RZefJ8ZFUQUWrjOliPJp8JQwcFAdNP_QsyHhSZexgP0"
        );
        let valid = first.receive(&second.proof())?;
        assert_eq!(
            URL_SAFE_NO_PAD.encode(valid.as_ref()),
            "bhY2PZ7LENdVTwFyXmQiFmAGxc7y4H7mjUf2N73Cvd8"
        );
        let reflected = second.proof();
        assert!(second.receive(&reflected).is_err());
        Ok(())
    }
}
