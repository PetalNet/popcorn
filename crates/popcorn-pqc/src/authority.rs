//! Verify against a locally pinned genesis and previous Roster. Persist votes,
//! Roster Lease high-water marks and consumed nonces transactionally before acting.
use crate::{
    MlDsa65KeyPair, MlDsa65PublicKey, MlDsa65Signature, PqcError, PqcResult, Record, Signed,
    digest, random,
};
use popcorn_core::{
    AvailabilityOffer, CollectiveId, ComputeTargetId, FulfillmentClaim, MemberId, MemberProfile,
    ModelRequest, NodeId, to_canonical_cbor,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_ROSTER_LEASE_SECS: i64 = 7 * 86400;
pub const MAX_DELEGATION_SECS: i64 = 90 * 86400;
pub const MAX_INVITE_TICKET_SECS: i64 = 48 * 3600;
pub const DEFAULT_INVITE_SECS: i64 = MAX_INVITE_TICKET_SECS;
pub const MAX_PAIRING_SECS: i64 = 600;

fn window(start: i64, end: i64, now: i64, max: i64) -> PqcResult<()> {
    if start < 0 || now < start || now >= end || end - start > max {
        return Err(PqcError::Time);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdmissionPolicy {
    #[default]
    AnyMember,
    NVouchers(u8),
    Majority,
}
record!(MemberRoot {
    generation: u32,
    public_key: MlDsa65PublicKey
});
pub type Members = BTreeMap<MemberId, MemberRoot>;
pub type Votes = BTreeMap<MemberId, MlDsa65Signature>;
pub type Certificate<T> = Signed<T, Votes>;

fn valid_members(id: &CollectiveId, members: &Members, policy: AdmissionPolicy) -> PqcResult<()> {
    if members.is_empty()
        || members.len() > 2048
        || members
            .iter()
            .any(|(mid, m)| *mid != m.public_key.member_id(id))
        || matches!(policy, AdmissionPolicy::NVouchers(0))
    {
        return Err(PqcError::InvalidRecord);
    }
    Ok(())
}
pub trait Ballot: Record {
    fn collective_id(&self) -> CollectiveId;
}
impl<T: Ballot> Certificate<T> {
    pub fn new(body: T) -> Self {
        Self {
            body,
            signature: Votes::new(),
        }
    }
    pub fn vote(&mut self, key: &MlDsa65KeyPair) -> PqcResult<()> {
        let member = key.public.member_id(&self.body.collective_id());
        if self.signature.contains_key(&member) {
            return Err(PqcError::InvalidRecord);
        }
        let sig = key.sign(&self.body.signing_bytes()?, T::CONTEXT.as_bytes())?;
        self.signature.insert(member, sig);
        Ok(())
    }
    fn verify_votes(&self, members: &Members, required: usize) -> PqcResult<()> {
        if self.signature.len() < required {
            return Err(PqcError::Quorum);
        }
        let msg = self.body.signing_bytes()?;
        for (mid, sig) in &self.signature {
            members
                .get(mid)
                .ok_or(PqcError::Signature)?
                .public_key
                .verify(&msg, T::CONTEXT.as_bytes(), sig)?;
        }
        Ok(())
    }
}
record!(GenesisBody {
    collective_id: CollectiveId,
    admission_policy: AdmissionPolicy,
    founders: Members
});
pub type CollectiveGenesis = Certificate<GenesisBody>;
impl Record for GenesisBody {
    const CONTEXT: &'static str = "popcorn/v1/genesis";
}
impl Ballot for GenesisBody {
    fn collective_id(&self) -> CollectiveId {
        self.collective_id
    }
}
impl CollectiveGenesis {
    pub fn verify(&self) -> PqcResult<()> {
        let b = &self.body;
        valid_members(&b.collective_id, &b.founders, b.admission_policy)?;
        self.verify_votes(&b.founders, b.founders.len())
    }
    pub fn genesis_digest_sha384(&self) -> PqcResult<[u8; 48]> {
        Ok(digest(&self.sealed_bytes()?))
    }
    pub fn genesis_commitment_sha256(&self) -> PqcResult<[u8; 32]> {
        Ok(Sha256::new()
            .chain_update(b"popcorn/v1/genesis-commitment")
            .chain_update(self.sealed_bytes()?)
            .finalize()
            .into())
    }
    pub fn initial_roster(&self) -> PqcResult<Roster> {
        self.verify()?;
        Ok(Roster {
            collective_id: self.body.collective_id,
            genesis_digest: self.genesis_digest_sha384()?,
            revision: 0,
            admission_policy: self.body.admission_policy,
            members: self.body.founders.clone(),
        })
    }
}
record!(Roster {
    collective_id: CollectiveId,
    #[serde(with = "crate::fixed")]
    genesis_digest: [u8; 48],
    revision: u64,
    admission_policy: AdmissionPolicy,
    members: Members
});
impl Roster {
    pub fn quorum(&self) -> usize {
        self.members.len() / 2 + 1
    }
    pub fn digest(&self) -> PqcResult<[u8; 48]> {
        valid_members(&self.collective_id, &self.members, self.admission_policy)?;
        Ok(digest(&to_canonical_cbor(&(
            "popcorn/v1/roster-state",
            crate::SUITE,
            self,
        ))?))
    }
    pub fn issuer(&self, id: MemberId) -> PqcResult<Issuer> {
        let root = self.members.get(&id).ok_or(PqcError::Signature)?;
        Ok(Issuer {
            collective_id: self.collective_id,
            genesis_digest: self.genesis_digest,
            issuer_member_id: id,
            generation: root.generation,
            revision: self.revision,
        })
    }
}
record!(TransitionBody {
    #[serde(with = "crate::fixed")]
    previous_digest: [u8; 48],
    previous_revision: u64,
    next: Roster,
    effective_at_unix: i64,
    admission_nonce: Option<[u8; 32]>
});
impl Record for TransitionBody {
    const CONTEXT: &'static str = "popcorn/v1/roster";
}
impl Ballot for TransitionBody {
    fn collective_id(&self) -> CollectiveId {
        self.next.collective_id
    }
}
pub type RosterTransition = Certificate<TransitionBody>;
impl RosterTransition {
    pub fn verify(&self, previous: &Roster) -> PqcResult<()> {
        let b = &self.body;
        let next = &b.next;
        if b.previous_digest != previous.digest()?
            || b.previous_revision != previous.revision
            || previous.revision.checked_add(1) != Some(next.revision)
            || next.collective_id != previous.collective_id
            || next.genesis_digest != previous.genesis_digest
            || b.effective_at_unix < 0
        {
            return Err(PqcError::Rollback);
        }
        valid_members(&next.collective_id, &next.members, next.admission_policy)?;
        // Only pure Member additions may use the Roster's admission policy.
        let only_additions = next.admission_policy == previous.admission_policy
            && next.members.len() > previous.members.len()
            && previous
                .members
                .iter()
                .all(|(id, root)| next.members.get(id) == Some(root));
        let required = if only_additions {
            match previous.admission_policy {
                AdmissionPolicy::AnyMember => 1,
                AdmissionPolicy::NVouchers(n) => usize::from(n).min(previous.members.len()).max(1),
                AdmissionPolicy::Majority => previous.quorum(),
            }
        } else {
            previous.quorum()
        };
        self.verify_votes(&previous.members, required)
    }
}
record!(LeaseBody {
    collective_id: CollectiveId,
    roster_revision: u64,
    #[serde(with = "crate::fixed")]
    roster_digest: [u8; 48],
    #[serde(with = "crate::fixed")]
    revocation_set_digest: [u8; 48],
    lease_seq: u64,
    issued_at_unix: i64,
    expires_at_unix: i64
});
impl Record for LeaseBody {
    const CONTEXT: &'static str = "popcorn/v1/roster-lease";
}
impl Ballot for LeaseBody {
    fn collective_id(&self) -> CollectiveId {
        self.collective_id
    }
}
pub type RosterLease = Certificate<LeaseBody>;

/// Local state for a single pinned Collective. Restore the last accepted body
/// from durable storage on restart. None is only for first enrollment.
pub struct LeaseState<'a> {
    pub roster: &'a Roster,
    pub revocation_set_digest: [u8; 48],
    pub highest: Option<LeaseBody>,
}
impl RosterLease {
    pub fn verify_lease(&self, state: &mut LeaseState<'_>, now_unix: i64) -> PqcResult<()> {
        let b = &self.body;
        let roster = state.roster;
        window(
            b.issued_at_unix,
            b.expires_at_unix,
            now_unix,
            MAX_ROSTER_LEASE_SECS,
        )?;
        if b.collective_id != roster.collective_id
            || b.roster_revision != roster.revision
            || b.roster_digest != roster.digest()?
            || b.revocation_set_digest != state.revocation_set_digest
        {
            return Err(PqcError::Rollback);
        }
        if state.highest.as_ref().is_some_and(|old| {
            old.collective_id != b.collective_id
                || old.roster_revision > b.roster_revision
                || old.issued_at_unix > b.issued_at_unix
                || (old.roster_revision == b.roster_revision
                    && (old.roster_digest != b.roster_digest
                        || old.lease_seq > b.lease_seq
                        || (old.lease_seq == b.lease_seq && old != b)))
        }) {
            return Err(PqcError::Rollback);
        }
        self.verify_votes(&roster.members, roster.quorum())?;
        state.highest = Some(b.clone());
        Ok(())
    }
}

record!(Issuer {
    collective_id: CollectiveId,
    #[serde(with = "crate::fixed")]
    genesis_digest: [u8; 48],
    issuer_member_id: MemberId,
    generation: u32,
    revision: u64
});
impl Issuer {
    fn key<'a>(&self, roster: &'a Roster) -> PqcResult<&'a MlDsa65PublicKey> {
        let current = roster.issuer(self.issuer_member_id)?;
        let key = &roster.members[&self.issuer_member_id].public_key;
        if self.revision > current.revision
            || self.collective_id != current.collective_id
            || self.generation != current.generation
            || self.genesis_digest != current.genesis_digest
            || self.issuer_member_id != key.member_id(&self.collective_id)
        {
            return Err(PqcError::Signature);
        }
        Ok(key)
    }
    fn check_signer(&self, key: &MlDsa65KeyPair) -> PqcResult<()> {
        if self.issuer_member_id != key.public.member_id(&self.collective_id) {
            return Err(PqcError::Signature);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DelegationScope {
    Worker,
    AdminRemote,
    BootstrapIssuer,
}
record!(DelegationBody {
    issuer: Issuer,
    scope: DelegationScope,
    node_ml_dsa_pk: MlDsa65PublicKey,
    node_id: NodeId,
    node_alias: String,
    #[serde(with = "crate::fixed")]
    lan_endpoint_id: [u8; 32],
    wan_endpoint_id: Option<[u8; 32]>,
    serial: u64,
    stream_epoch: u64,
    issued_at_unix: i64,
    expires_at_unix: i64,
    allowed_targets: Vec<ComputeTargetId>
});
impl Record for DelegationBody {
    const CONTEXT: &'static str = "popcorn/v1/delegation";
}
impl DelegationBody {
    fn validate(&self, now: i64) -> PqcResult<()> {
        window(
            self.issued_at_unix,
            self.expires_at_unix,
            now,
            MAX_DELEGATION_SECS,
        )?;
        if self.node_id != self.node_ml_dsa_pk.node_id(&self.issuer.collective_id)
            || self.node_alias.trim().is_empty()
            || self.node_ml_dsa_pk.member_id(&self.issuer.collective_id)
                == self.issuer.issuer_member_id
        {
            return Err(PqcError::InvalidRecord);
        }
        Ok(())
    }
}
pub type NodeDelegation = Signed<DelegationBody>;
impl NodeDelegation {
    pub fn sign(body: DelegationBody, key: &MlDsa65KeyPair) -> PqcResult<Self> {
        body.issuer.check_signer(key)?;
        body.validate(body.issued_at_unix)?;
        Self::issue(body, key)
    }
    pub fn verify(
        &self,
        roster: &Roster,
        now: i64,
        revocations: &[NodeDelegationRevocation],
    ) -> PqcResult<()> {
        let b = &self.body;
        b.validate(now)?;
        self.check(b.issuer.key(roster)?)?;
        for rev in revocations {
            let r = &rev.body;
            if r.node_id == b.node_id
                && r.serial == b.serial
                && r.issuer.issuer_member_id == b.issuer.issuer_member_id
                && r.issuer.collective_id == b.issuer.collective_id
            {
                rev.verify(roster)?;
                return Err(PqcError::Revoked);
            }
        }
        Ok(())
    }
}
record!(RevocationBody {
    issuer: Issuer,
    serial: u64,
    node_id: NodeId,
    effective_revision: u64,
    accepted_through_seq: Option<u64>
});
impl Record for RevocationBody {
    const CONTEXT: &'static str = "popcorn/v1/revocation";
}
pub type NodeDelegationRevocation = Signed<RevocationBody>;
impl NodeDelegationRevocation {
    pub fn sign(body: RevocationBody, key: &MlDsa65KeyPair) -> PqcResult<Self> {
        body.issuer.check_signer(key)?;
        Self::issue(body, key)
    }
    pub fn verify(&self, roster: &Roster) -> PqcResult<()> {
        self.check(self.body.issuer.key(roster)?)
    }
}

record!(InviteTicket {
    issuer: Issuer,
    bootstrap_node_id: NodeId,
    #[serde(with = "crate::fixed")]
    bootstrap_endpoint_id: [u8; 32],
    #[serde(with = "crate::fixed")]
    nonce: [u8; 32],
    #[serde(with = "crate::fixed")]
    bootstrap_secret_commitment: [u8; 32],
    confirm_on_redeem: bool,
    intended_member_pk_hash: Option<[u8; 32]>,
    contact_hints: Vec<String>,
    issued_at_unix: i64,
    expires_at_unix: i64
});
impl Record for InviteTicket {
    const CONTEXT: &'static str = "popcorn/v1/invite-ticket";
}
impl InviteTicket {
    fn validate(&self, now: i64) -> PqcResult<()> {
        window(
            self.issued_at_unix,
            self.expires_at_unix,
            now,
            MAX_INVITE_TICKET_SECS,
        )
    }

    pub fn new(
        issuer: Issuer,
        bootstrap_node_id: NodeId,
        bootstrap_endpoint_id: [u8; 32],
        secret: &[u8; 32],
        now: i64,
    ) -> PqcResult<Self> {
        let ticket = Self {
            issuer,
            bootstrap_node_id,
            bootstrap_endpoint_id,
            nonce: random()?,
            bootstrap_secret_commitment: crate::bootstrap_secret_commitment(secret),
            confirm_on_redeem: true,
            intended_member_pk_hash: None,
            contact_hints: vec![],
            issued_at_unix: now,
            expires_at_unix: now.checked_add(DEFAULT_INVITE_SECS).ok_or(PqcError::Time)?,
        };
        ticket.validate(now)?;
        Ok(ticket)
    }
}
pub type SignedInviteTicket = Signed<InviteTicket>;
record!(PairingOffer {
    issuer: Issuer,
    admin_device_id: NodeId,
    #[serde(with = "crate::fixed")]
    bootstrap_endpoint_id: [u8; 32],
    #[serde(with = "crate::fixed")]
    nonce: [u8; 32],
    #[serde(with = "crate::fixed")]
    bootstrap_secret_commitment: [u8; 32],
    scope: DelegationScope,
    issued_at_unix: i64,
    expires_at_unix: i64
});
impl Record for PairingOffer {
    const CONTEXT: &'static str = "popcorn/v1/pairing-offer";
}
pub type SignedPairingOffer = Signed<PairingOffer>;
impl SignedPairingOffer {
    pub fn sign(body: PairingOffer, key: &MlDsa65KeyPair) -> PqcResult<Self> {
        body.issuer.check_signer(key)?;
        body.validate(body.issued_at_unix)?;
        Self::issue(body, key)
    }
    pub fn verify(&self, roster: &Roster, now: i64) -> PqcResult<()> {
        self.body.validate(now)?;
        self.check(self.body.issuer.key(roster)?)
    }
    /// Supply the issuer's spent set inside the durable redemption transaction.
    pub fn redeem(
        &self,
        roster: &Roster,
        now: i64,
        spent: &mut BTreeSet<[u8; 32]>,
    ) -> PqcResult<()> {
        self.verify(roster, now)?;
        if !spent.insert(self.body.nonce) {
            return Err(PqcError::Replay);
        }
        Ok(())
    }
}
impl PairingOffer {
    fn validate(&self, now: i64) -> PqcResult<()> {
        if self.scope == DelegationScope::BootstrapIssuer {
            return Err(PqcError::InvalidRecord);
        }
        window(
            self.issued_at_unix,
            self.expires_at_unix,
            now,
            MAX_PAIRING_SECS,
        )
    }
}
impl SignedInviteTicket {
    pub fn sign(body: InviteTicket, key: &MlDsa65KeyPair) -> PqcResult<Self> {
        body.issuer.check_signer(key)?;
        body.validate(body.issued_at_unix)?;
        Self::issue(body, key)
    }
    pub fn verify(&self, roster: &Roster, now: i64) -> PqcResult<()> {
        let b = &self.body;
        b.validate(now)?;
        if b.issuer.revision != roster.revision {
            return Err(PqcError::Rollback);
        }
        self.check(b.issuer.key(roster)?)
    }
}

// Core payloads carry their scoped signer ID. The caller supplies the
// corresponding trusted root or authorized delegated Node key.
macro_rules! portable {
    ($alias:ident,$payload:ty,$ctx:literal,$id:ident,$field:ident) => {
        impl Record for $payload {
            const CONTEXT: &'static str = concat!("popcorn/v1/", $ctx);
        }
        pub type $alias = Signed<$payload>;
        impl $alias {
            pub fn sign(body: $payload, key: &MlDsa65KeyPair) -> PqcResult<Self> {
                if key.public.$id(&body.collective_id) != body.$field {
                    return Err(PqcError::Signature);
                }
                Self::issue(body, key)
            }
            pub fn verify(&self, key: &MlDsa65PublicKey) -> PqcResult<()> {
                if key.$id(&self.body.collective_id) != self.body.$field {
                    return Err(PqcError::Signature);
                }
                self.check(key)
            }
        }
    };
}
portable!(
    SignedMemberProfile,
    MemberProfile,
    "member-profile",
    member_id,
    member_id
);
portable!(
    SignedAvailabilityOffer,
    AvailabilityOffer,
    "availability-offer",
    node_id,
    node_id
);
portable!(
    SignedModelRequest,
    ModelRequest,
    "model-request",
    member_id,
    requester_member_id
);
portable!(
    SignedFulfillmentClaim,
    FulfillmentClaim,
    "fulfillment-claim",
    node_id,
    node_id
);
