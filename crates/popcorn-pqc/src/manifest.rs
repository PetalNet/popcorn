use crate::{MlDsa65KeyPair, MlDsa65PublicKey, PqcError, PqcResult, Record, Signed};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

record!(PlatformArtifact {
    os: String,
    arch: String,
    url: String,
    #[serde(with = "crate::fixed")]
    sha256: [u8; 32],
    size_bytes: u64
});
impl PlatformArtifact {
    pub fn matches(&self, bytes: &[u8]) -> bool {
        self.size_bytes == bytes.len() as u64
            && self.sha256 == <[u8; 32]>::from(Sha256::digest(bytes))
    }
}
record!(ReleaseManifest {
    version: String,
    artifacts: Vec<PlatformArtifact>
});
impl Record for ReleaseManifest {
    const CONTEXT: &'static str = "popcorn/v1/release-manifest";
}
impl ReleaseManifest {
    fn validate(&self) -> PqcResult<()> {
        let mut targets = BTreeSet::new();
        if self.version.is_empty()
            || self.artifacts.is_empty()
            || self.artifacts.iter().any(|a| {
                a.os.is_empty()
                    || a.arch.is_empty()
                    || a.url.is_empty()
                    || a.size_bytes == 0
                    || !targets.insert((&a.os, &a.arch))
            })
        {
            return Err(PqcError::InvalidRecord);
        }
        Ok(())
    }
}
pub type SignedReleaseManifest = Signed<ReleaseManifest>;
impl SignedReleaseManifest {
    pub fn sign(body: ReleaseManifest, key: &MlDsa65KeyPair) -> PqcResult<Self> {
        body.validate()?;
        Self::issue(body, key)
    }
    pub fn verify(&self, pinned: &[MlDsa65PublicKey]) -> PqcResult<()> {
        self.body.validate()?;
        let bytes = self.body.signing_bytes()?;
        pinned
            .iter()
            .any(|pk| {
                pk.verify(&bytes, ReleaseManifest::CONTEXT.as_bytes(), &self.signature)
                    .is_ok()
            })
            .then_some(())
            .ok_or(PqcError::Signature)
    }
}
