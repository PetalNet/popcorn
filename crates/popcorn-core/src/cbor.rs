use std::io::Cursor;

use ciborium::Value;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256, Sha384};

use crate::errors::CoreError;

/// Encode any `Serialize` value into deterministic canonical CBOR (RFC 8949 §4.2.1):
/// - Map keys are recursively canonicalized and sorted by bytewise lexicographic order
///   of their canonical CBOR encoding.
/// - Duplicate map keys and non-finite `NaN` floats are rejected.
pub fn to_canonical_cbor<T: Serialize>(value: &T) -> Result<Vec<u8>, CoreError> {
    let raw_val = Value::serialized(value).map_err(|e| CoreError::CborEncode(e.to_string()))?;
    let canonical_val = canonicalize_value(raw_val)?;
    encode_value(&canonical_val)
}

/// Strictly decode canonical CBOR into `T`:
/// - Rejects empty payloads.
/// - Rejects any trailing bytes after the root CBOR item.
/// - Rejects duplicate keys and any noncanonical encoding.
pub fn from_canonical_cbor_strict<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, CoreError> {
    if bytes.is_empty() {
        return Err(CoreError::EmptyCborPayload);
    }

    let mut cursor = Cursor::new(bytes);
    let value: Value =
        ciborium::de::from_reader(&mut cursor).map_err(|e| CoreError::CborDecode(e.to_string()))?;

    let consumed = cursor.position() as usize;
    if consumed != bytes.len() {
        return Err(CoreError::TrailingCborBytes {
            trailing: bytes.len().saturating_sub(consumed),
        });
    }

    // Canonicalization also rejects duplicate map keys recursively.
    if to_canonical_cbor(&value)? != bytes {
        return Err(CoreError::CborDecode("noncanonical CBOR encoding".into()));
    }

    value
        .deserialized::<T>()
        .map_err(|e| CoreError::CborDecode(e.to_string()))
}

/// Compute lowercase hex-encoded SHA-384 digest.
pub fn sha384_hex(data: &[u8]) -> String {
    let mut hasher = Sha384::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// Compute raw 32-byte SHA-256 digest.
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Compute lowercase hex-encoded SHA-256 digest.
pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256_bytes(data))
}

fn encode_value(value: &Value) -> Result<Vec<u8>, CoreError> {
    let mut buf = Vec::new();
    ciborium::ser::into_writer(value, &mut buf)
        .map_err(|e| CoreError::CborEncode(e.to_string()))?;
    Ok(buf)
}

fn canonicalize_value(value: Value) -> Result<Value, CoreError> {
    match value {
        Value::Float(f) => {
            if f.is_nan() {
                return Err(CoreError::NonFiniteFloat);
            }
            Ok(Value::Float(f))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(canonicalize_value(item)?);
            }
            Ok(Value::Array(out))
        }
        Value::Map(entries) => {
            let mut keyed: Vec<(Vec<u8>, Value, Value)> = Vec::with_capacity(entries.len());
            for (k, v) in entries {
                let ck = canonicalize_value(k)?;
                let cv = canonicalize_value(v)?;
                let encoded_key = encode_value(&ck)?;
                keyed.push((encoded_key, ck, cv));
            }
            // RFC 8949 §4.2.1: bytewise lexicographic ordering of encoded keys.
            keyed.sort_by(|a, b| a.0.cmp(&b.0));
            for window in keyed.windows(2) {
                if window[0].0 == window[1].0 {
                    return Err(CoreError::DuplicateCborMapKey);
                }
            }
            let sorted = keyed.into_iter().map(|(_, k, v)| (k, v)).collect();
            Ok(Value::Map(sorted))
        }
        Value::Tag(tag, inner) => {
            let c_inner = canonicalize_value(*inner)?;
            Ok(Value::Tag(tag, Box::new(c_inner)))
        }
        other => Ok(other),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn canonical_cbor_is_deterministic_across_map_insertion_orders() {
        let mut map_a = HashMap::new();
        map_a.insert("zebra", 1u32);
        map_a.insert("alpha", 2u32);
        map_a.insert("bb", 3u32);
        map_a.insert("a", 4u32);

        let mut map_b = HashMap::new();
        map_b.insert("a", 4u32);
        map_b.insert("bb", 3u32);
        map_b.insert("alpha", 2u32);
        map_b.insert("zebra", 1u32);

        let bytes_a = to_canonical_cbor(&map_a).unwrap();
        let bytes_b = to_canonical_cbor(&map_b).unwrap();
        assert_eq!(bytes_a, bytes_b);

        let decoded: HashMap<String, u32> = from_canonical_cbor_strict(&bytes_a).unwrap();
        assert_eq!(decoded.get("zebra"), Some(&1));
        assert_eq!(decoded.get("a"), Some(&4));
    }

    #[test]
    fn strict_cbor_rejects_noncanonical_encodings() {
        for bytes in [
            &[0xa2, 2, 0, 1, 0][..], // unsorted keys
            &[0x18, 1],              // non-minimal integer
            &[0x9f, 1, 0xff],        // indefinite array
            &[0xbf, 1, 2, 0xff],     // indefinite map
        ] {
            assert!(matches!(
                from_canonical_cbor_strict::<Value>(bytes),
                Err(CoreError::CborDecode(_))
            ));
        }
    }

    #[test]
    fn strict_cbor_rejects_trailing_bytes_and_empty_input() {
        let mut bytes = to_canonical_cbor(&"hello").unwrap();
        bytes.push(0x00);

        let err = from_canonical_cbor_strict::<String>(&bytes).unwrap_err();
        assert!(matches!(err, CoreError::TrailingCborBytes { trailing: 1 }));

        let empty_err = from_canonical_cbor_strict::<String>(&[]).unwrap_err();
        assert!(matches!(empty_err, CoreError::EmptyCborPayload));
    }

    #[test]
    fn canonical_cbor_rejects_nan_floats_and_duplicate_keys() {
        let nan_err = to_canonical_cbor(&f64::NAN).unwrap_err();
        assert!(matches!(nan_err, CoreError::NonFiniteFloat));

        // Manually construct a CBOR map with duplicate key "k"
        let dup_map = Value::Map(vec![
            (Value::Text("k".into()), Value::Integer(1.into())),
            (Value::Text("k".into()), Value::Integer(2.into())),
        ]);
        let mut raw = Vec::new();
        ciborium::ser::into_writer(&dup_map, &mut raw).unwrap();
        let err = from_canonical_cbor_strict::<Value>(&raw).unwrap_err();
        assert!(matches!(err, CoreError::DuplicateCborMapKey));
    }

    #[test]
    fn hash_helpers_match_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha384_hex(b""),
            "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b"
        );
    }
}
