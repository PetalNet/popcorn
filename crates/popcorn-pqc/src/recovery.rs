use crate::{MlDsa65KeyPair, PqcError, PqcResult, SUITE, decode_record, random};
use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use argon2::{Algorithm, Argon2, Params, Version};
use bip39::{Language, Mnemonic};
use hkdf::Hkdf;
use popcorn_core::{CollectiveId, to_canonical_cbor};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::{ZeroizeOnDrop, Zeroizing};

#[derive(ZeroizeOnDrop)]
pub struct RecoverySecret([u8; 32]);
impl RecoverySecret {
    pub fn generate() -> PqcResult<Self> {
        Ok(Self(random()?))
    }
    pub fn from_entropy(entropy: [u8; 32]) -> Self {
        Self(entropy)
    }
    pub fn from_mnemonic(phrase: &str) -> PqcResult<Self> {
        if phrase.split_whitespace().count() != 24 {
            return Err(PqcError::Mnemonic);
        }
        let mnemonic = Mnemonic::parse_in_normalized(Language::English, phrase)
            .map_err(|_| PqcError::Mnemonic)?;
        let (entropy, len) = mnemonic.to_entropy_array();
        let entropy = Zeroizing::new(entropy);
        Ok(Self(
            entropy[..len].try_into().map_err(|_| PqcError::Mnemonic)?,
        ))
    }
    pub fn to_mnemonic(&self) -> Zeroizing<String> {
        Zeroizing::new(
            Mnemonic::from_entropy(&self.0)
                .expect("256-bit entropy")
                .to_string(),
        )
    }
    pub fn derive_collective_root(
        &self,
        collective_id: &CollectiveId,
        generation: u32,
    ) -> MlDsa65KeyPair {
        let info = to_canonical_cbor(&("member-root", SUITE, collective_id, generation))
            .expect("fixed CBOR fields");
        let mut seed = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(Some(b"popcorn/recovery/v1"), &self.0)
            .expand(&info, seed.as_mut())
            .expect("32 byte output");
        MlDsa65KeyPair::from_seed(&seed)
    }
}
record!(RecoveryManifest {
    collective_id: CollectiveId,
    generation: u32,
    #[serde(with = "crate::fixed")]
    pinned_genesis_digest: [u8; 48],
});

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct EncryptedKeyfile {
    pub version: u8,
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
    #[serde(with = "crate::fixed")]
    pub salt: [u8; 16],
    #[serde(with = "crate::fixed")]
    pub nonce: [u8; 12],
    pub ciphertext: Vec<u8>,
}
impl EncryptedKeyfile {
    fn cipher(&self, password: &[u8]) -> PqcResult<Aes256Gcm> {
        if self.version != 1
            || !(19456..=131072).contains(&self.memory_kib)
            || !(2..=6).contains(&self.iterations)
            || !(1..=4).contains(&self.parallelism)
            || password.is_empty()
        {
            return Err(PqcError::Parameters);
        }
        let params = Params::new(self.memory_kib, self.iterations, self.parallelism, Some(32))
            .map_err(|_| PqcError::Parameters)?;
        let mut key = Zeroizing::new([0u8; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password, &self.salt, key.as_mut())
            .map_err(|_| PqcError::Keyfile)?;
        Ok(Aes256Gcm::new((&*key).into()))
    }
    fn aad(&self) -> PqcResult<Vec<u8>> {
        Ok(to_canonical_cbor(&(
            "popcorn/keyfile",
            self.version,
            "argon2id-v19",
            self.memory_kib,
            self.iterations,
            self.parallelism,
            self.salt,
            self.nonce,
        ))?)
    }
    /// The encrypted payload is exactly 32 raw entropy bytes followed by the CBOR manifest.
    pub fn seal(
        secret: &RecoverySecret,
        manifest: &[RecoveryManifest],
        password: impl AsRef<[u8]>,
    ) -> PqcResult<Self> {
        if manifest.is_empty() || manifest.len() > 4096 {
            return Err(PqcError::InvalidRecord);
        }
        let mut file = Self {
            version: 1,
            memory_kib: 65536,
            iterations: 3,
            parallelism: 1,
            salt: random()?,
            nonce: random()?,
            ciphertext: vec![],
        };
        let metadata = to_canonical_cbor(&manifest)?;
        let mut buf = Zeroizing::new(Vec::with_capacity(32 + metadata.len()));
        buf.extend_from_slice(&secret.0);
        buf.extend_from_slice(&metadata);
        file.ciphertext = file
            .cipher(password.as_ref())?
            .encrypt(
                Nonce::from_slice(&file.nonce),
                Payload {
                    msg: &buf,
                    aad: &file.aad()?,
                },
            )
            .map_err(|_| PqcError::Keyfile)?;
        Ok(file)
    }
    pub fn open(
        &self,
        password: impl AsRef<[u8]>,
    ) -> PqcResult<(RecoverySecret, Vec<RecoveryManifest>)> {
        if !(49..=512 * 1024).contains(&self.ciphertext.len()) {
            return Err(PqcError::Keyfile);
        }
        let plain = Zeroizing::new(
            self.cipher(password.as_ref())?
                .decrypt(
                    Nonce::from_slice(&self.nonce),
                    Payload {
                        msg: &self.ciphertext,
                        aad: &self.aad()?,
                    },
                )
                .map_err(|_| PqcError::Keyfile)?,
        );
        let manifest: Vec<RecoveryManifest> = decode_record(&plain[32..])?;
        if manifest.is_empty() || manifest.len() > 4096 {
            return Err(PqcError::InvalidRecord);
        }
        Ok((
            RecoverySecret(plain[..32].try_into().map_err(|_| PqcError::Keyfile)?),
            manifest,
        ))
    }
}
