//! Four-byte header: PC, version, then purpose (high nibble) and hint (low).
use crate::{PqcError, PqcResult, random};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use qrcode::{EcLevel, QrCode, Version};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

pub const QR_LEN: usize = 146;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum QrPurpose {
    InviteTicket = 1,
    WorkerPairing = 2,
    MobileAdminRemote = 3,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactHint {
    None,
    IPv4Port([u8; 4], u16),
    RelayIdPort(u32, u16),
}
#[derive(PartialEq, Eq)]
pub struct QrCommitment {
    pub purpose: QrPurpose,
    pub genesis_commitment: [u8; 32],
    pub bootstrap_endpoint_id: [u8; 32],
    pub object_commitment: [u8; 32],
    pub bootstrap_secret: [u8; 32],
    pub expires_at_unix: u64,
    pub contact_hint: ContactHint,
}
impl Drop for QrCommitment {
    fn drop(&mut self) {
        self.bootstrap_secret.zeroize()
    }
}
impl QrCommitment {
    /// Verify pins and the signed object against an authenticated Roster.
    /// The transport still needs proof of possession by the named Node.
    pub fn verify_object(
        &self,
        genesis: &crate::CollectiveGenesis,
        roster: &crate::Roster,
        sealed: &[u8],
        now: i64,
    ) -> PqcResult<()> {
        use crate::{DelegationScope, SignedInviteTicket, SignedPairingOffer, decode_record};
        if self.object_commitment != object_commitment(sealed)
            || self.genesis_commitment != genesis.genesis_commitment_sha256()?
            || genesis.genesis_digest_sha384()? != roster.genesis_digest
            || genesis.body.collective_id != roster.collective_id
        {
            return Err(PqcError::Qr);
        }
        genesis.verify()?;
        let (endpoint, expiry, commitment) = match self.purpose {
            QrPurpose::InviteTicket => {
                let ticket: SignedInviteTicket = decode_record(sealed)?;
                ticket.verify(roster, now)?;
                let b = ticket.body;
                (
                    b.bootstrap_endpoint_id,
                    b.expires_at_unix,
                    b.bootstrap_secret_commitment,
                )
            }
            QrPurpose::WorkerPairing | QrPurpose::MobileAdminRemote => {
                let offer: SignedPairingOffer = decode_record(sealed)?;
                offer.verify(roster, now)?;
                let b = offer.body;
                let scope = if self.purpose == QrPurpose::WorkerPairing {
                    DelegationScope::Worker
                } else {
                    DelegationScope::AdminRemote
                };
                if b.scope != scope {
                    return Err(PqcError::Qr);
                }
                (
                    b.bootstrap_endpoint_id,
                    b.expires_at_unix,
                    b.bootstrap_secret_commitment,
                )
            }
        };
        if self.bootstrap_endpoint_id != endpoint
            || self.expires_at_unix != expiry as u64
            || bootstrap_secret_commitment(&self.bootstrap_secret) != commitment
        {
            return Err(PqcError::Qr);
        }
        Ok(())
    }

    pub fn encode(&self) -> [u8; QR_LEN] {
        let mut out = [0; QR_LEN];
        let (kind, addr, port) = match self.contact_hint {
            ContactHint::None => (0, [0; 4], 0),
            ContactHint::IPv4Port(ip, p) => (1, ip, p),
            ContactHint::RelayIdPort(id, p) => (2, id.to_be_bytes(), p),
        };
        out[..4].copy_from_slice(&[b'P', b'C', 1, (self.purpose as u8) << 4 | kind]);
        out[4..36].copy_from_slice(&self.genesis_commitment);
        out[36..68].copy_from_slice(&self.bootstrap_endpoint_id);
        out[68..100].copy_from_slice(&self.object_commitment);
        out[100..132].copy_from_slice(&self.bootstrap_secret);
        out[132..140].copy_from_slice(&self.expires_at_unix.to_be_bytes());
        out[140..144].copy_from_slice(&addr);
        out[144..].copy_from_slice(&port.to_be_bytes());
        out
    }
    pub fn decode(b: &[u8]) -> PqcResult<Self> {
        if b.len() != QR_LEN || &b[..3] != b"PC\x01" {
            return Err(PqcError::Qr);
        }
        let purpose = match b[3] >> 4 {
            1 => QrPurpose::InviteTicket,
            2 => QrPurpose::WorkerPairing,
            3 => QrPurpose::MobileAdminRemote,
            _ => return Err(PqcError::Qr),
        };
        let addr = b[140..144].try_into().map_err(|_| PqcError::Qr)?;
        let port = u16::from_be_bytes(b[144..].try_into().map_err(|_| PqcError::Qr)?);
        let contact_hint = match b[3] & 15 {
            0 if b[140..] == [0; 6] => ContactHint::None,
            1 => ContactHint::IPv4Port(addr, port),
            2 => ContactHint::RelayIdPort(u32::from_be_bytes(addr), port),
            _ => return Err(PqcError::Qr),
        };
        Ok(Self {
            purpose,
            genesis_commitment: b[4..36].try_into().map_err(|_| PqcError::Qr)?,
            bootstrap_endpoint_id: b[36..68].try_into().map_err(|_| PqcError::Qr)?,
            object_commitment: b[68..100].try_into().map_err(|_| PqcError::Qr)?,
            bootstrap_secret: b[100..132].try_into().map_err(|_| PqcError::Qr)?,
            expires_at_unix: u64::from_be_bytes(b[132..140].try_into().map_err(|_| PqcError::Qr)?),
            contact_hint,
        })
    }
    pub fn to_token(&self) -> String {
        URL_SAFE_NO_PAD.encode(&Zeroizing::new(self.encode())[..])
    }
    pub fn from_token(s: &str) -> PqcResult<Self> {
        if s.len() != 195 {
            return Err(PqcError::Qr);
        }
        Self::decode(&Zeroizing::new(
            URL_SAFE_NO_PAD.decode(s).map_err(|_| PqcError::Qr)?,
        ))
    }
    pub fn matrix(&self) -> PqcResult<QrCode> {
        let bytes = Zeroizing::new(self.encode());
        let code = QrCode::with_error_correction_level(&bytes[..], EcLevel::Q)
            .map_err(|_| PqcError::Qr)?;
        if !matches!(code.version(), Version::Normal(1..=10)) {
            return Err(PqcError::Qr);
        }
        Ok(code)
    }
}
pub fn generate_bootstrap_secret() -> PqcResult<[u8; 32]> {
    random()
}
pub fn object_commitment(sealed: &[u8]) -> [u8; 32] {
    Sha256::digest(sealed).into()
}
pub fn bootstrap_secret_commitment(secret: &[u8; 32]) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"popcorn/v1/bootstrap-secret")
        .chain_update(secret)
        .finalize()
        .into()
}
pub fn derive_bootstrap_lookup_id(secret: &[u8; 32]) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"popcorn/v1/bootstrap-lookup")
        .chain_update(secret)
        .finalize()
        .into()
}
pub fn derive_bootstrap_proof_key(secret: &[u8; 32], commitment: &[u8; 32]) -> [u8; 32] {
    let mut key = [0; 32];
    Hkdf::<Sha256>::new(Some(commitment), secret)
        .expand(b"popcorn/v1/bootstrap-proof", &mut key)
        .expect("32 byte output");
    key
}
/// The transcript must include ordered challenges, endpoints, purpose,
/// object commitment and the local TLS exporter.
#[derive(Clone, Copy)]
pub enum ProofRole {
    Dialer,
    Listener,
}
fn proof(key: &[u8; 32], role: ProofRole, transcript: &[u8]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC key");
    mac.update(match role {
        ProofRole::Dialer => b"popcorn/v1/bootstrap/dialer",
        ProofRole::Listener => b"popcorn/v1/bootstrap/listener",
    });
    mac.update(transcript);
    mac
}
pub fn bootstrap_proof_tag(key: &[u8; 32], role: ProofRole, transcript: &[u8]) -> [u8; 32] {
    proof(key, role, transcript).finalize().into_bytes().into()
}
pub fn verify_bootstrap_proof(
    key: &[u8; 32],
    role: ProofRole,
    transcript: &[u8],
    tag: &[u8],
) -> bool {
    proof(key, role, transcript).verify_slice(tag).is_ok()
}
pub fn derive_sas_6digit(transcript_hash: &[u8]) -> String {
    let bytes = Sha256::new()
        .chain_update(b"popcorn/v1/sas")
        .chain_update(transcript_hash)
        .finalize();
    let mut prefix = [0; 8];
    prefix.copy_from_slice(&bytes[..8]);
    format!("{:06}", u64::from_be_bytes(prefix) % 1_000_000)
}
