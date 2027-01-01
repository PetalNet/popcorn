use crate::{PqcError, PqcResult, digest, fixed, random};
use fips204::{
    ml_dsa_65 as ml,
    traits::{KeyGen, SerDes, Signer, Verifier},
};
use popcorn_core::{CollectiveId, MemberId, NodeId, to_canonical_cbor};
use serde::{Deserialize, Serialize};
use zeroize::{ZeroizeOnDrop, Zeroizing};

pub const SUITE: &str = "ML-DSA-65";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MlDsa65PublicKey(#[serde(with = "fixed")] pub [u8; 1952]);
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MlDsa65Signature(#[serde(with = "fixed")] pub [u8; 3309]);
#[derive(ZeroizeOnDrop)]
pub struct MlDsa65SecretKey(ml::PrivateKey);

pub struct MlDsa65KeyPair {
    pub public: MlDsa65PublicKey,
    secret: Box<MlDsa65SecretKey>,
}
impl MlDsa65KeyPair {
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        let (pk, sk) = ml::KG::keygen_from_seed(seed);
        Self {
            public: MlDsa65PublicKey(pk.into_bytes()),
            secret: Box::new(MlDsa65SecretKey(sk)),
        }
    }
    pub fn generate() -> PqcResult<Self> {
        Ok(Self::from_seed(&Zeroizing::new(random()?)))
    }
    pub fn sign(&self, msg: &[u8], ctx: &[u8]) -> PqcResult<MlDsa65Signature> {
        self.secret
            .0
            .try_sign(msg, ctx)
            .map(MlDsa65Signature)
            .map_err(|_| PqcError::Signing)
    }
    pub fn verify(&self, msg: &[u8], ctx: &[u8], sig: &MlDsa65Signature) -> PqcResult<()> {
        self.public.verify(msg, ctx, sig)
    }
}
impl MlDsa65PublicKey {
    pub fn verify(&self, msg: &[u8], ctx: &[u8], sig: &MlDsa65Signature) -> PqcResult<()> {
        let pk = ml::PublicKey::try_from_bytes(self.0).map_err(|_| PqcError::Signature)?;
        if !pk.verify(msg, &sig.0, ctx) {
            return Err(PqcError::Signature);
        }
        Ok(())
    }
    pub fn member_id(&self, id: &CollectiveId) -> MemberId {
        MemberId(scoped_key_id(SUITE, id, "member-root", self))
    }
    pub fn node_id(&self, id: &CollectiveId) -> NodeId {
        NodeId(scoped_key_id(SUITE, id, "node", self))
    }
}
pub fn scoped_key_id(
    suite: &str,
    id: &CollectiveId,
    role: &str,
    pk: &MlDsa65PublicKey,
) -> [u8; 48] {
    digest(
        &to_canonical_cbor(&("popcorn/v1/key-id", suite, id, role, pk)).expect("fixed CBOR fields"),
    )
}
