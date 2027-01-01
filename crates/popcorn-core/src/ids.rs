use std::fmt;
use std::str::FromStr;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

use crate::errors::CoreError;

macro_rules! define_byte_id {
    ($name:ident, $len:expr, $doc:expr) => {
        #[doc = $doc]
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; $len]);

        impl $name {
            pub const LEN: usize = $len;

            pub const fn from_bytes(bytes: [u8; $len]) -> Self {
                Self(bytes)
            }

            pub const fn as_bytes(&self) -> &[u8; $len] {
                &self.0
            }

            pub fn to_hex(&self) -> String {
                hex::encode(self.0)
            }

            pub fn short_hex(&self) -> String {
                hex::encode(&self.0[..4])
            }

            pub fn from_hex(s: &str) -> Result<Self, CoreError> {
                let bytes = hex::decode(s).map_err(|e| CoreError::InvalidHexId(e.to_string()))?;
                if bytes.len() != $len {
                    return Err(CoreError::InvalidIdLength {
                        expected: $len,
                        actual: bytes.len(),
                    });
                }
                let mut arr = [0u8; $len];
                arr.copy_from_slice(&bytes);
                Ok(Self(arr))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.to_hex())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.short_hex())
            }
        }

        impl FromStr for $name {
            type Err = CoreError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::from_hex(s)
            }
        }

        impl From<[u8; $len]> for $name {
            fn from(bytes: [u8; $len]) -> Self {
                Self(bytes)
            }
        }

        impl AsRef<[u8]> for $name {
            fn as_ref(&self) -> &[u8] {
                &self.0
            }
        }

        impl Serialize for $name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                if serializer.is_human_readable() {
                    serializer.serialize_str(&self.to_hex())
                } else {
                    serializer.serialize_bytes(&self.0)
                }
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                struct ByteIdVisitor;

                impl<'de> Visitor<'de> for ByteIdVisitor {
                    type Value = $name;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        write!(
                            formatter,
                            "{} as {} raw bytes or {}-char hex string",
                            stringify!($name),
                            $len,
                            $len * 2
                        )
                    }

                    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
                    where
                        E: de::Error,
                    {
                        if v.len() != $len {
                            return Err(E::invalid_length(v.len(), &self));
                        }
                        let mut arr = [0u8; $len];
                        arr.copy_from_slice(v);
                        Ok($name(arr))
                    }

                    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
                    where
                        E: de::Error,
                    {
                        $name::from_hex(v).map_err(E::custom)
                    }

                    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
                    where
                        A: de::SeqAccess<'de>,
                    {
                        let mut arr = [0u8; $len];
                        for (i, slot) in arr.iter_mut().enumerate() {
                            *slot = seq
                                .next_element()?
                                .ok_or_else(|| de::Error::invalid_length(i, &self))?;
                        }
                        if seq.next_element::<u8>()?.is_some() {
                            return Err(de::Error::invalid_length($len + 1, &self));
                        }
                        Ok($name(arr))
                    }
                }

                if deserializer.is_human_readable() {
                    deserializer.deserialize_str(ByteIdVisitor)
                } else {
                    deserializer.deserialize_bytes(ByteIdVisitor)
                }
            }
        }
    };
}

macro_rules! define_string_id {
    ($name:ident, $doc:expr) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_string())
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

define_byte_id!(
    CollectiveId,
    32,
    "32-byte genesis identifier uniquely scoping a Collective."
);

define_byte_id!(
    MemberId,
    48,
    "48-byte SHA-384 Collective-scoped Member public key identifier."
);

define_byte_id!(
    NodeId,
    48,
    "48-byte SHA-384 Collective-scoped Node public key identifier."
);

define_string_id!(
    ComputeTargetId,
    "Unique identifier for a Compute Target on a Node (e.g., `gpu-0`, `metal-0`)."
);

/// Opaque URL path segment for a local Endpoint Binding.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct BindingId(String);

impl<'de> Deserialize<'de> for BindingId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_new(String::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

impl From<String> for BindingId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl fmt::Display for BindingId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl AsRef<str> for BindingId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl From<&str> for BindingId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

define_string_id!(
    RequestId,
    "Unique identifier for an inference request or Model Request."
);

define_string_id!(
    ModelRevisionId,
    "Immutable revision identifier for a canonical Model Descriptor."
);

impl BindingId {
    pub fn try_new(value: impl Into<String>) -> Result<Self, CoreError> {
        let value = value.into();
        if !(1..=64).contains(&value.len())
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(CoreError::InvalidBindingId);
        }
        Ok(Self(value))
    }

    /// Panics on invalid IDs. Use `try_new` for untrusted input.
    pub fn new(value: impl Into<String>) -> Self {
        Self::try_new(value).expect("invalid binding ID")
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn generate() -> Self {
        Self(Uuid::new_v4().simple().to_string())
    }
}

impl RequestId {
    pub fn generate() -> Self {
        Self(Uuid::new_v4().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cbor::{from_canonical_cbor_strict, to_canonical_cbor};

    #[test]
    fn binding_ids_are_single_safe_path_segments() {
        for value in [
            "",
            "..",
            "../admin",
            "a/b",
            "%2f",
            "a?b",
            "a#b",
            "a b",
            "é",
            &"x".repeat(65),
        ] {
            assert!(BindingId::try_new(value).is_err());
            assert!(serde_json::from_value::<BindingId>(value.into()).is_err());
            assert!(
                from_canonical_cbor_strict::<BindingId>(&to_canonical_cbor(&value).unwrap())
                    .is_err()
            );
        }
        for id in [
            BindingId::generate(),
            BindingId::new("a"),
            BindingId::new("Az_-".repeat(16)),
        ] {
            assert_eq!(
                serde_json::from_value::<BindingId>(id.as_str().into()).unwrap(),
                id
            );
            assert_eq!(
                from_canonical_cbor_strict::<BindingId>(&to_canonical_cbor(&id).unwrap()).unwrap(),
                id
            );
        }
    }

    #[test]
    fn fixed_ids_roundtrip_hex_json_and_cbor() {
        let cid = CollectiveId([0xAB; 32]);
        let mid = MemberId([0x12; 48]);
        let nid = NodeId([0xCD; 48]);

        assert_eq!(CollectiveId::from_hex(&cid.to_hex()).unwrap(), cid);
        assert_eq!(MemberId::from_hex(&mid.to_hex()).unwrap(), mid);
        assert_eq!(NodeId::from_hex(&nid.to_hex()).unwrap(), nid);

        // JSON roundtrip
        let json = serde_json::to_string(&(cid, mid, nid)).unwrap();
        let (cid2, mid2, nid2): (CollectiveId, MemberId, NodeId) =
            serde_json::from_str(&json).unwrap();
        assert_eq!((cid, mid, nid), (cid2, mid2, nid2));

        // Canonical CBOR roundtrip
        let cbor = to_canonical_cbor(&(cid, mid, nid)).unwrap();
        let (cid3, mid3, nid3): (CollectiveId, MemberId, NodeId) =
            from_canonical_cbor_strict(&cbor).unwrap();
        assert_eq!((cid, mid, nid), (cid3, mid3, nid3));
    }

    #[test]
    fn fixed_ids_reject_invalid_hex_and_length() {
        assert!(CollectiveId::from_hex("not-hex").is_err());
        assert!(CollectiveId::from_hex("abcd").is_err());
        assert!(MemberId::from_hex(&hex::encode([0u8; 32])).is_err());
    }
}
