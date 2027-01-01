use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{CollectiveId, MemberId, RequestId};

/// Local owner-configured Priority Tier ranking ordering own workloads and joined Collectives
/// during compute contention.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorityTierConfig {
    /// Ranked Collectives where index 0 is the highest-priority Collective.
    pub ranked_collectives: Vec<CollectiveId>,
    /// Optional per-Member priority override (lower numeric value = higher priority).
    pub member_overrides: BTreeMap<MemberId, u32>,
    /// Opt-in flag allowing the Node owner's own workloads to immediately drain guest jobs.
    pub own_workloads_preempt_guests: bool,
}

/// Computed admission rank for a request.
/// Implements `Ord` such that a **higher** `AdmissionRank` represents **higher priority**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "tier", rename_all = "snake_case")]
pub enum AdmissionRank {
    /// Lowest priority: Collective not listed in `ranked_collectives`.
    UnrankedCollective,
    /// Listed Collective tier (`index == 0` is highest among Collectives).
    CollectiveTier { index: usize },
    /// Per-Member override (`rank == 0` is highest among Member overrides).
    MemberOverride { rank: u32 },
    /// Highest priority: workload from the Node owner's own Nodes.
    OwnNode,
}

impl AdmissionRank {
    fn discriminant_priority(&self) -> u8 {
        match self {
            Self::UnrankedCollective => 0,
            Self::CollectiveTier { .. } => 1,
            Self::MemberOverride { .. } => 2,
            Self::OwnNode => 3,
        }
    }
}

impl PartialOrd for AdmissionRank {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for AdmissionRank {
    fn cmp(&self, other: &Self) -> Ordering {
        match self
            .discriminant_priority()
            .cmp(&other.discriminant_priority())
        {
            Ordering::Equal => match (self, other) {
                (Self::CollectiveTier { index: a }, Self::CollectiveTier { index: b }) => b.cmp(a),
                (Self::MemberOverride { rank: a }, Self::MemberOverride { rank: b }) => b.cmp(a),
                _ => Ordering::Equal,
            },
            ord => ord,
        }
    }
}

impl PriorityTierConfig {
    /// Compute the effective `AdmissionRank` for an incoming request.
    pub fn rank_for(
        &self,
        is_own_node: bool,
        collective_id: &CollectiveId,
        member_id: &MemberId,
    ) -> AdmissionRank {
        if is_own_node {
            return AdmissionRank::OwnNode;
        }
        if let Some(&override_rank) = self.member_overrides.get(member_id) {
            return AdmissionRank::MemberOverride {
                rank: override_rank,
            };
        }
        if let Some(index) = self
            .ranked_collectives
            .iter()
            .position(|c| c == collective_id)
        {
            return AdmissionRank::CollectiveTier { index };
        }
        AdmissionRank::UnrankedCollective
    }
}

/// Slot occupied inside a `PriorityAdmissionGate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveSlot {
    pub request_id: RequestId,
    pub rank: AdmissionRank,
    pub is_own_node: bool,
}

/// Outcome of attempting to admit a request into a Compute Target's `PriorityAdmissionGate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum AdmissionDecision {
    /// Immediately admitted into the running slot.
    Admitted,
    /// Placed into the single cancellable wait slot, optionally displacing a lower-priority waiter.
    Queued { replaced_waiter: Option<RequestId> },
    /// Duplicate active ID or both slots full with equal or higher priority -> HTTP 429 `queue_full`.
    QueueFull,
}

/// Enforces the exact 1 running + 1 cancellable wait slot invariant per Compute Target.
#[derive(Debug, Clone, Default)]
pub struct PriorityAdmissionGate {
    running: Option<ActiveSlot>,
    waiting: Option<ActiveSlot>,
}

impl PriorityAdmissionGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn running(&self) -> Option<&ActiveSlot> {
        self.running.as_ref()
    }

    pub fn waiting(&self) -> Option<&ActiveSlot> {
        self.waiting.as_ref()
    }

    /// Number of queued waiters (0 or 1).
    pub fn waiting_count(&self) -> u8 {
        u8::from(self.waiting.is_some())
    }

    /// Total occupied slots (running + waiting, 0..=2).
    pub fn occupied_slots(&self) -> u8 {
        u8::from(self.running.is_some()) + u8::from(self.waiting.is_some())
    }

    /// Attempt to admit a request into the 1 running + 1 wait slot gate.
    pub fn try_admit(
        &mut self,
        request_id: RequestId,
        rank: AdmissionRank,
        is_own_node: bool,
    ) -> AdmissionDecision {
        if self
            .running
            .iter()
            .chain(&self.waiting)
            .any(|slot| slot.request_id == request_id)
        {
            return AdmissionDecision::QueueFull;
        }
        let slot = ActiveSlot {
            request_id,
            rank,
            is_own_node,
        };

        if self.running.is_none() {
            self.running = Some(slot);
            return AdmissionDecision::Admitted;
        }

        match &self.waiting {
            None => {
                self.waiting = Some(slot);
                AdmissionDecision::Queued {
                    replaced_waiter: None,
                }
            }
            Some(existing) => {
                if slot.rank > existing.rank {
                    let evicted = self.waiting.replace(slot).map(|s| s.request_id);
                    AdmissionDecision::Queued {
                        replaced_waiter: evicted,
                    }
                } else {
                    AdmissionDecision::QueueFull
                }
            }
        }
    }

    /// If `own_workloads_preempt_guests` is enabled and an incoming own-Node workload arrives
    /// while a guest job is running, returns the guest `RequestId` that should be drained/preempted.
    pub fn guest_to_preempt_for_own_workload(
        &self,
        incoming_is_own: bool,
        config: &PriorityTierConfig,
    ) -> Option<RequestId> {
        if incoming_is_own
            && config.own_workloads_preempt_guests
            && let Some(running) = &self.running
            && !running.is_own_node
        {
            return Some(running.request_id.clone());
        }
        None
    }

    /// Complete the running request and promote any waiting request into the running slot.
    /// Returns the newly promoted `RequestId`, if any.
    pub fn complete_running(&mut self, request_id: &RequestId) -> Option<RequestId> {
        if self
            .running
            .as_ref()
            .is_some_and(|s| &s.request_id == request_id)
        {
            self.running = self.waiting.take();
            return self.running.as_ref().map(|s| s.request_id.clone());
        }
        None
    }

    /// Cancel either the waiting or running request by `RequestId`.
    /// If the running request is cancelled, any waiting request is promoted.
    pub fn cancel(&mut self, request_id: &RequestId) -> bool {
        if self
            .waiting
            .as_ref()
            .is_some_and(|s| &s.request_id == request_id)
        {
            self.waiting = None;
            return true;
        }
        if self
            .running
            .as_ref()
            .is_some_and(|s| &s.request_id == request_id)
        {
            self.running = self.waiting.take();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_ids_cannot_queue_or_replace_a_waiter() {
        let mut gate = PriorityAdmissionGate::new();
        let low = AdmissionRank::UnrankedCollective;
        gate.try_admit(RequestId::new("a"), low, false);
        assert_eq!(
            gate.try_admit(RequestId::new("a"), AdmissionRank::OwnNode, true),
            AdmissionDecision::QueueFull
        );
        assert!(gate.waiting().is_none());
        gate.try_admit(RequestId::new("b"), low, false);
        for id in ["a", "b"] {
            assert_eq!(
                gate.try_admit(RequestId::new(id), AdmissionRank::OwnNode, true),
                AdmissionDecision::QueueFull
            );
        }
        assert_eq!(gate.waiting().unwrap().request_id, RequestId::new("b"));
        assert_eq!(gate.waiting().unwrap().rank, low);
    }

    #[test]
    fn priority_ranking_orders_own_overrides_and_collectives() {
        let family = CollectiveId([1u8; 32]);
        let friends = CollectiveId([2u8; 32]);
        let other = CollectiveId([3u8; 32]);
        let vip = MemberId([9u8; 48]);
        let normal = MemberId([10u8; 48]);

        let mut overrides = BTreeMap::new();
        overrides.insert(vip, 0);

        let cfg = PriorityTierConfig {
            ranked_collectives: vec![family, friends],
            member_overrides: overrides,
            own_workloads_preempt_guests: true,
        };

        let r_own = cfg.rank_for(true, &other, &normal);
        let r_vip = cfg.rank_for(false, &friends, &vip);
        let r_family = cfg.rank_for(false, &family, &normal);
        let r_friends = cfg.rank_for(false, &friends, &normal);
        let r_other = cfg.rank_for(false, &other, &normal);

        assert!(r_own > r_vip);
        assert!(r_vip > r_family);
        assert!(r_family > r_friends);
        assert!(r_friends > r_other);
    }

    #[test]
    fn admission_gate_enforces_one_plus_one_and_higher_tier_waiter_preemption() {
        let mut gate = PriorityAdmissionGate::new();

        // 1st request -> Admitted
        assert_eq!(
            gate.try_admit(
                RequestId::new("req-1"),
                AdmissionRank::CollectiveTier { index: 1 },
                false
            ),
            AdmissionDecision::Admitted
        );

        // 2nd request (low priority) -> Queued
        assert_eq!(
            gate.try_admit(
                RequestId::new("req-2"),
                AdmissionRank::UnrankedCollective,
                false
            ),
            AdmissionDecision::Queued {
                replaced_waiter: None
            }
        );

        // 3rd request (equal priority to waiter) -> QueueFull (HTTP 429)
        assert_eq!(
            gate.try_admit(
                RequestId::new("req-3"),
                AdmissionRank::UnrankedCollective,
                false
            ),
            AdmissionDecision::QueueFull
        );

        // 4th request (higher priority than waiter) -> replaces req-2
        assert_eq!(
            gate.try_admit(
                RequestId::new("req-4"),
                AdmissionRank::CollectiveTier { index: 0 },
                false
            ),
            AdmissionDecision::Queued {
                replaced_waiter: Some(RequestId::new("req-2"))
            }
        );

        // Completing req-1 promotes req-4
        assert_eq!(
            gate.complete_running(&RequestId::new("req-1")),
            Some(RequestId::new("req-4"))
        );
        assert_eq!(gate.occupied_slots(), 1);
    }

    #[test]
    fn own_workload_preempts_guest_when_enabled() {
        let cfg = PriorityTierConfig {
            ranked_collectives: vec![],
            member_overrides: BTreeMap::new(),
            own_workloads_preempt_guests: true,
        };
        let mut gate = PriorityAdmissionGate::new();
        gate.try_admit(
            RequestId::new("guest-1"),
            AdmissionRank::CollectiveTier { index: 0 },
            false,
        );

        assert_eq!(
            gate.guest_to_preempt_for_own_workload(true, &cfg),
            Some(RequestId::new("guest-1"))
        );
        assert_eq!(gate.guest_to_preempt_for_own_workload(false, &cfg), None);
    }
}
