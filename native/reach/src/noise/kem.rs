use ml_kem::{
    MlKem768,
    kem::{Decapsulate, Encapsulate, Kem as _, KeyExport},
    ml_kem_768::{Ciphertext, DecapsulationKey, EncapsulationKey},
};
use snow::{
    Error,
    params::{CipherChoice, DHChoice, HashChoice, KemChoice},
    resolvers::{CryptoResolver, DefaultResolver},
    types::{Cipher, Dh, Hash, Kem, Random},
};
use zeroize::Zeroizing;

pub struct Resolver;

impl CryptoResolver for Resolver {
    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        DefaultResolver.resolve_rng()
    }

    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        DefaultResolver.resolve_dh(choice)
    }

    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        DefaultResolver.resolve_hash(choice)
    }

    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn Cipher>> {
        DefaultResolver.resolve_cipher(choice)
    }

    fn resolve_kem(&self, _: &KemChoice) -> Option<Box<dyn Kem>> {
        Some(Box::new(HybridKem {
            secret: None,
            public: [0; 1184],
        }))
    }
}

struct HybridKem {
    secret: Option<DecapsulationKey>,
    public: [u8; 1184],
}

impl Kem for HybridKem {
    fn name(&self) -> &'static str {
        "MLKEM768"
    }

    fn pub_len(&self) -> usize {
        self.public.len()
    }

    fn ciphertext_len(&self) -> usize {
        1088
    }

    fn shared_secret_len(&self) -> usize {
        32
    }

    fn generate(&mut self, _: &mut dyn Random) {
        let (secret, public) = MlKem768::generate_keypair();
        self.public.copy_from_slice(&public.to_bytes());
        self.secret = Some(secret);
    }

    fn pubkey(&self) -> &[u8] {
        &self.public
    }

    fn encapsulate(
        &self,
        remote: &[u8],
        secret_out: &mut [u8],
        ciphertext_out: &mut [u8],
    ) -> Result<(usize, usize), Error> {
        let bytes = remote.try_into().map_err(|_| Error::Kem)?;
        let public = EncapsulationKey::new(bytes).map_err(|_| Error::Kem)?;
        let (ciphertext, secret) = public.encapsulate();
        let secret = Zeroizing::new(<[u8; 32]>::from(secret));
        secret_out
            .get_mut(..secret.len())
            .ok_or(Error::Kem)?
            .copy_from_slice(secret.as_ref());
        ciphertext_out
            .get_mut(..ciphertext.len())
            .ok_or(Error::Kem)?
            .copy_from_slice(&ciphertext);
        Ok((secret.len(), ciphertext.len()))
    }

    fn decapsulate(&self, ciphertext: &[u8], secret_out: &mut [u8]) -> Result<usize, Error> {
        let secret = self.secret.as_ref().ok_or(Error::Kem)?;
        let ciphertext: &Ciphertext = ciphertext.try_into().map_err(|_| Error::Kem)?;
        let shared = Zeroizing::new(<[u8; 32]>::from(secret.decapsulate(ciphertext)));
        secret_out
            .get_mut(..shared.len())
            .ok_or(Error::Kem)?
            .copy_from_slice(shared.as_ref());
        Ok(shared.len())
    }
}
