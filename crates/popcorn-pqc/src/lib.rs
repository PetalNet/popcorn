//! Popcorn v1 signing, recovery, governance and bootstrap primitives.
#![forbid(unsafe_code)]

use popcorn_core::{from_canonical_cbor_strict, to_canonical_cbor};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha384};

#[derive(Debug, thiserror::Error)]
pub enum PqcError {
    #[error(transparent)]
    Core(#[from] popcorn_core::CoreError),
    #[error("invalid or noncanonical record")]
    InvalidRecord,
    #[error("invalid signature or signer")]
    Signature,
    #[error("ML-DSA signing failed")]
    Signing,
    #[error("operating system randomness unavailable")]
    Random,
    #[error("expected a valid 24-word English BIP-39 phrase")]
    Mnemonic,
    #[error("unsupported keyfile version or KDF parameters")]
    Parameters,
    #[error("keyfile authentication failed")]
    Keyfile,
    #[error("invalid time interval or expired authorization")]
    Time,
    #[error("insufficient distinct eligible Member signatures")]
    Quorum,
    #[error("stale or conflicting authority state")]
    Rollback,
    #[error("revoked Node Delegation")]
    Revoked,
    #[error("invalid bootstrap commitment")]
    Qr,
    #[error("capability already used")]
    Replay,
}
pub type PqcResult<T> = Result<T, PqcError>;
use PqcError::InvalidRecord;

pub(crate) fn random<const N: usize>() -> PqcResult<[u8; N]> {
    use rand::RngCore;
    let mut bytes = [0; N];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| PqcError::Random)?;
    Ok(bytes)
}

const MAX_RECORD_BYTES: usize = 16 * 1024 * 1024;
pub fn decode_record<T: DeserializeOwned + Serialize>(bytes: &[u8]) -> PqcResult<T> {
    if bytes.len() > MAX_RECORD_BYTES {
        return Err(InvalidRecord);
    }
    let record = from_canonical_cbor_strict(bytes)?;
    if to_canonical_cbor(&record)? != bytes {
        return Err(InvalidRecord);
    }
    Ok(record)
}

fn digest(bytes: &[u8]) -> [u8; 48] {
    Sha384::digest(bytes).into()
}

mod fixed {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    pub fn serialize<S: Serializer, const N: usize>(v: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
        if s.is_human_readable() {
            s.serialize_str(&hex::encode(v))
        } else {
            s.serialize_bytes(v)
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(
        d: D,
    ) -> Result<[u8; N], D::Error> {
        if d.is_human_readable() {
            let mut out = [0; N];
            hex::decode_to_slice(String::deserialize(d)?, &mut out).map_err(D::Error::custom)?;
            Ok(out)
        } else {
            struct Bytes<const N: usize>;
            impl<'de, const N: usize> serde::de::Visitor<'de> for Bytes<N> {
                type Value = [u8; N];
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    write!(f, "{N} bytes")
                }
                fn visit_bytes<E: Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                    v.try_into().map_err(|_| E::invalid_length(v.len(), &self))
                }
            }
            d.deserialize_bytes(Bytes)
        }
    }
}

// A named API with a positional, fixed-arity wire format. Field order is protocol.
macro_rules! record {
    ($name:ident { $($(#[$attr:meta])* $field:ident : $ty:ty),+ $(,)? }) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name { $(pub $field: $ty),+ }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                #[derive(serde::Serialize)]
                struct Wire<'a>($( $(#[$attr])* &'a $ty),+);
                Wire($(&self.$field),+).serialize(s)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                #[derive(serde::Deserialize)]
                struct Wire($( $(#[$attr])* $ty),+);
                let Wire($($field),+) = Wire::deserialize(d)?;
                Ok(Self { $($field),+ })
            }
        }
    };
}

pub mod authority;
pub mod manifest;
pub mod merkle;
pub mod mldsa;
pub mod qr;
pub mod recovery;
pub use authority::*;
pub use manifest::*;
pub use merkle::*;
pub use mldsa::*;
pub use qr::*;
pub use recovery::*;

pub trait Record: Serialize {
    const CONTEXT: &'static str;
    fn signing_bytes(&self) -> PqcResult<Vec<u8>>
    where
        Self: Sized,
    {
        let bytes = to_canonical_cbor(&(1u8, SUITE, Self::CONTEXT, self))?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(InvalidRecord);
        }
        Ok(bytes)
    }
}

/// A signed record with either a single signature or a certificate. Authorization checks live on each concrete type.
#[derive(Debug, Clone, PartialEq)]
pub struct Signed<T, A = MlDsa65Signature> {
    pub body: T,
    pub signature: A,
}
impl<T: Record, A: Serialize> Serialize for Signed<T, A> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        ((1u8, SUITE, T::CONTEXT, &self.body), &self.signature).serialize(s)
    }
}
impl<'de, T: Record + Deserialize<'de>, A: Deserialize<'de>> Deserialize<'de> for Signed<T, A> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let ((v, suite, kind, body), signature): ((u8, String, String, T), _) =
            Deserialize::deserialize(d)?;
        if v != 1 || suite != SUITE || kind != T::CONTEXT {
            return Err(serde::de::Error::custom("wrong signed record domain"));
        }
        Ok(Self { body, signature })
    }
}
impl<T: Record> Signed<T> {
    fn issue(body: T, key: &MlDsa65KeyPair) -> PqcResult<Self> {
        let signature = key.sign(&body.signing_bytes()?, T::CONTEXT.as_bytes())?;
        Ok(Self { body, signature })
    }
    fn check(&self, key: &MlDsa65PublicKey) -> PqcResult<()> {
        key.verify(
            &self.body.signing_bytes()?,
            T::CONTEXT.as_bytes(),
            &self.signature,
        )
    }
}
impl<T: Record, A: Serialize> Signed<T, A> {
    pub fn sealed_bytes(&self) -> PqcResult<Vec<u8>> {
        let bytes = to_canonical_cbor(self)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(InvalidRecord);
        }
        Ok(bytes)
    }
}
#[cfg(test)]
mod tests;
