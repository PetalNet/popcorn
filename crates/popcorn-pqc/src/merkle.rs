//! RFC 9162 ordered trees. Proof siblings are ordered from leaf to root.
use crate::{MlDsa65KeyPair, MlDsa65PublicKey, PqcError, PqcResult, Record, Signed, digest};
use popcorn_core::{CollectiveId, NodeId};
use sha2::{Digest, Sha384};

fn leaf_hash(bytes: &[u8]) -> [u8; 48] {
    Sha384::new()
        .chain_update([0])
        .chain_update(bytes)
        .finalize()
        .into()
}
fn branch(left: [u8; 48], right: [u8; 48]) -> [u8; 48] {
    Sha384::new()
        .chain_update([1])
        .chain_update(left)
        .chain_update(right)
        .finalize()
        .into()
}
// Largest power of two strictly below n, including for n near usize::MAX.
fn split(n: usize) -> usize {
    1 << ((n - 1).ilog2())
}
pub fn merkle_root_sha384(leaves: &[Vec<u8>]) -> [u8; 48] {
    match leaves {
        [] => digest(&[]),
        [leaf] => leaf_hash(leaf),
        _ => {
            let (l, r) = leaves.split_at(split(leaves.len()));
            branch(merkle_root_sha384(l), merkle_root_sha384(r))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MerkleInclusionProof {
    pub index: usize,
    pub tree_size: usize,
    pub siblings: Vec<[u8; 48]>,
}
pub fn inclusion_proof(leaves: &[Vec<u8>], index: usize) -> PqcResult<MerkleInclusionProof> {
    if index >= leaves.len() {
        return Err(PqcError::InvalidRecord);
    }
    let mut proof = MerkleInclusionProof {
        index,
        tree_size: leaves.len(),
        siblings: vec![],
    };
    let (mut slice, mut i) = (leaves, index);
    while slice.len() > 1 {
        let (l, r) = slice.split_at(split(slice.len()));
        let sibling;
        if i < l.len() {
            slice = l;
            sibling = r;
        } else {
            i -= l.len();
            slice = r;
            sibling = l;
        }
        proof.siblings.push(merkle_root_sha384(sibling));
    }
    proof.siblings.reverse();
    Ok(proof)
}
pub fn verify_inclusion_proof(
    leaf: &[u8],
    proof: &MerkleInclusionProof,
    expected_root: &[u8; 48],
) -> bool {
    let (mut i, mut n) = (proof.index, proof.tree_size);
    if i >= n || proof.siblings.len() > usize::BITS as usize {
        return false;
    }
    let mut hash = leaf_hash(leaf);
    // Collapse a promoted rightmost subtree before taking the next sibling.
    for &sibling in &proof.siblings {
        if n <= 1 {
            return false;
        }
        if i == n - 1 {
            while i & 1 == 0 {
                i >>= 1;
                n = n.div_ceil(2);
            }
        }
        hash = if i & 1 == 1 {
            branch(sibling, hash)
        } else {
            branch(hash, sibling)
        };
        i >>= 1;
        n = n.div_ceil(2);
    }
    n == 1 && &hash == expected_root
}
mod optional_digest {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    #[derive(Serialize, Deserialize)]
    struct Hash(#[serde(with = "crate::fixed")] [u8; 48]);
    pub fn serialize<S: Serializer>(v: &Option<[u8; 48]>, s: S) -> Result<S::Ok, S::Error> {
        v.map(Hash).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[u8; 48]>, D::Error> {
        Ok(Option::<Hash>::deserialize(d)?.map(|h| h.0))
    }
}
record!(HistoryBatchHeader {
    collective_id: CollectiveId,
    writer_node_id: NodeId,
    delegation_serial: u64,
    roster_revision: u64,
    epoch: u64,
    first_seq: u64,
    last_seq: u64,
    leaf_count: u32,
    coverage_start_unix: i64,
    coverage_end_unix: i64,
    #[serde(with = "crate::fixed")]
    merkle_root: [u8; 48],
    #[serde(with = "optional_digest")]
    prev_seal_digest: Option<[u8; 48]>
});
impl Record for HistoryBatchHeader {
    const CONTEXT: &'static str = "popcorn/v1/history-batch";
}
impl HistoryBatchHeader {
    fn validate(&self, pk: &MlDsa65PublicKey) -> PqcResult<()> {
        if self.writer_node_id != pk.node_id(&self.collective_id)
            || !(1..=256).contains(&self.leaf_count)
            || self.last_seq.checked_sub(self.first_seq) != Some(u64::from(self.leaf_count) - 1)
            || self.coverage_start_unix < 0
            || self.coverage_end_unix < self.coverage_start_unix
        {
            return Err(PqcError::InvalidRecord);
        }
        Ok(())
    }
    fn check_leaves(&self, leaves: &[Vec<u8>]) -> PqcResult<()> {
        if self.leaf_count as usize != leaves.len()
            || leaves.iter().map(Vec::len).sum::<usize>() > 65536
            || merkle_root_sha384(leaves) != self.merkle_root
        {
            return Err(PqcError::InvalidRecord);
        }
        Ok(())
    }
}
pub type SignedHistoryBatch = Signed<HistoryBatchHeader>;
impl SignedHistoryBatch {
    pub fn sign(header: HistoryBatchHeader, key: &MlDsa65KeyPair) -> PqcResult<Self> {
        header.validate(&key.public)?;
        Self::issue(header, key)
    }
    pub fn verify(&self, pk: &MlDsa65PublicKey) -> PqcResult<()> {
        self.body.validate(pk)?;
        self.check(pk)
    }
    pub fn verify_leaves(&self, pk: &MlDsa65PublicKey, leaves: &[Vec<u8>]) -> PqcResult<()> {
        self.verify(pk)?;
        self.body.check_leaves(leaves)
    }
    pub fn seal_digest(&self) -> PqcResult<[u8; 48]> {
        Ok(digest(&self.sealed_bytes()?))
    }
}
