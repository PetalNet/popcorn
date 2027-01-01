use super::*;
use popcorn_core::{CollectiveId, MemberProfile, sha256_bytes};
use qrcode::Version;
use std::collections::BTreeSet;

const ID: CollectiveId = CollectiveId([1; 32]);
fn keys(i: u8) -> MlDsa65KeyPair {
    MlDsa65KeyPair::from_seed(&[i; 32])
}
fn genesis(n: u8) -> (CollectiveGenesis, Vec<MlDsa65KeyPair>) {
    let keys: Vec<_> = (1..=n).map(keys).collect();
    let founders = keys
        .iter()
        .map(|k| {
            (
                k.public.member_id(&ID),
                MemberRoot {
                    generation: 1,
                    public_key: k.public.clone(),
                },
            )
        })
        .collect();
    let mut g = CollectiveGenesis::new(GenesisBody {
        collective_id: ID,
        admission_policy: AdmissionPolicy::AnyMember,
        founders,
    });
    for key in &keys {
        g.vote(key).unwrap()
    }
    (g, keys)
}
fn roundtrip<
    T: Record + DeserializeOwned + PartialEq + std::fmt::Debug,
    A: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
>(
    v: &Signed<T, A>,
) {
    let mut bytes = v.sealed_bytes().unwrap();
    assert_eq!(&decode_record::<Signed<T, A>>(&bytes).unwrap(), v);
    bytes.push(0);
    assert!(decode_record::<Signed<T, A>>(&bytes).is_err());
}
#[test]
fn pure_context_and_serialization() {
    let key = MlDsa65KeyPair::generate().unwrap();
    let sig = key.sign(b"abc", b"ctx").unwrap();
    assert_ne!(sig, key.sign(b"abc", b"ctx").unwrap());
    key.verify(b"abc", b"ctx", &sig).unwrap();
    assert!(key.verify(b"abc", b"other", &sig).is_err());
    assert!(key.verify(b"abcd", b"ctx", &sig).is_err());
    assert!(key.sign(b"abc", &[0; 256]).is_err());
    let json = serde_json::to_string(&sig).unwrap();
    assert_eq!(json.len(), 6620);
    assert_eq!(
        serde_json::from_str::<MlDsa65Signature>(&json).unwrap(),
        sig
    );
    assert!(serde_json::from_str::<MlDsa65PublicKey>("\"ab\"").is_err());
    assert_eq!(to_canonical_cbor(&key.public).unwrap().len(), 1955);
    assert_ne!(key.public.member_id(&ID).0, key.public.node_id(&ID).0);
}
#[test]
fn recovery_vector_and_isolation() {
    let phrase = format!("{}art", "abandon ".repeat(23));
    let secret = RecoverySecret::from_mnemonic(&phrase).unwrap();
    assert_eq!(*secret.to_mnemonic(), phrase);
    assert!(RecoverySecret::from_mnemonic(&"abandon ".repeat(24)).is_err());
    assert!(RecoverySecret::from_mnemonic(&format!("{}about", "abandon ".repeat(11))).is_err());
    let pk = secret.derive_collective_root(&ID, 1).public;
    let seed =
        hex::decode("905552ed2c935ab366b9515e21d35e3ab90541edfd87fdf1e962a73ce8f4ec47").unwrap();
    assert_eq!(
        pk,
        MlDsa65KeyPair::from_seed(&seed.try_into().unwrap()).public
    );
    assert_eq!(
        pk,
        RecoverySecret::from_entropy([0; 32])
            .derive_collective_root(&ID, 1)
            .public
    );
    assert_ne!(
        pk,
        secret
            .derive_collective_root(&CollectiveId([2; 32]), 1)
            .public
    );
    assert_ne!(pk, secret.derive_collective_root(&ID, 2).public);
}
#[test]
fn keyfile_authentication_and_bounds() {
    let secret = RecoverySecret::generate().unwrap();
    let metadata = [RecoveryManifest {
        collective_id: ID,
        generation: 5,
        pinned_genesis_digest: [42; 48],
    }];
    let file = EncryptedKeyfile::seal(&secret, &metadata, "pass").unwrap();
    let mut file: EncryptedKeyfile = decode_record(&to_canonical_cbor(&file).unwrap()).unwrap();
    let (restored, manifest) = file.open("pass").unwrap();
    assert_eq!(manifest, metadata);
    assert!(*restored.to_mnemonic() == *secret.to_mnemonic());
    assert!(matches!(file.open("wrong"), Err(PqcError::Keyfile)));
    file.ciphertext[0] ^= 1;
    assert!(matches!(file.open("pass"), Err(PqcError::Keyfile)));
    file.memory_kib = u32::MAX;
    assert!(matches!(file.open("pass"), Err(PqcError::Parameters)));
    file.memory_kib = 65536;
    file.iterations = u32::MAX;
    assert!(matches!(file.open("pass"), Err(PqcError::Parameters)));
    file.iterations = 3;
    file.parallelism = 0;
    assert!(matches!(file.open("pass"), Err(PqcError::Parameters)));
}
#[test]
fn majority_and_predecessor() {
    for (n, threshold) in [(2, 2), (3, 2), (4, 3)] {
        let (g, roots) = genesis(n);
        roundtrip(&g);
        let roster = g.initial_roster().unwrap();
        assert_eq!(roster.quorum(), threshold);
        let mut next = roster.clone();
        next.revision = 1;
        next.members.remove(&roots[0].public.member_id(&ID));
        let mut t = RosterTransition::new(TransitionBody {
            previous_digest: roster.digest().unwrap(),
            previous_revision: 0,
            next,
            effective_at_unix: 2,
            admission_nonce: None,
        });
        for k in &roots[..threshold - 1] {
            t.vote(k).unwrap()
        }
        assert!(t.vote(&roots[0]).is_err());
        assert!(matches!(t.verify(&roster), Err(PqcError::Quorum)));
        let mut foreign = t.clone();
        foreign.vote(&keys(99)).unwrap();
        assert!(foreign.verify(&roster).is_err());
        t.vote(&roots[threshold - 1]).unwrap();
        t.verify(&roster).unwrap();
        assert!(t.verify(&t.body.next).is_err());
        roundtrip(&t);
    }
}
#[test]
fn lease_limits_quorum_and_rollback() {
    let (g, roots) = genesis(2);
    let roster = g.initial_roster().unwrap();
    let mut state = LeaseState {
        roster: &roster,
        revocation_set_digest: [9; 48],
        highest: None,
    };
    let mut lease = RosterLease::new(LeaseBody {
        collective_id: ID,
        roster_revision: 0,
        roster_digest: roster.digest().unwrap(),
        revocation_set_digest: [9; 48],
        lease_seq: 5,
        issued_at_unix: 10,
        expires_at_unix: 10 + MAX_ROSTER_LEASE_SECS,
    });
    lease.vote(&roots[0]).unwrap();
    assert!(matches!(
        lease.verify_lease(&mut state, 10),
        Err(PqcError::Quorum)
    ));
    lease.vote(&roots[1]).unwrap();
    assert!(lease.verify_lease(&mut state, 9).is_err());
    lease.verify_lease(&mut state, 10).unwrap();
    lease
        .verify_lease(&mut state, 9 + MAX_ROSTER_LEASE_SECS)
        .unwrap();
    assert!(matches!(
        lease.verify_lease(&mut state, 10 + MAX_ROSTER_LEASE_SECS),
        Err(PqcError::Time)
    ));
    for (seq, extra) in [(4, 0), (6, 1)] {
        let mut stale = RosterLease::new(LeaseBody {
            lease_seq: seq,
            expires_at_unix: lease.body.expires_at_unix + extra,
            ..lease.body.clone()
        });
        for k in &roots {
            stale.vote(k).unwrap()
        }
        assert!(stale.verify_lease(&mut state, 11).is_err());
    }
    state.revocation_set_digest = [0; 48];
    assert!(lease.verify_lease(&mut state, 11).is_err());
    assert_eq!(state.highest.unwrap(), lease.body);
}
#[test]
fn delegation_limit_and_revocation() {
    let (g, roots) = genesis(1);
    let roster = g.initial_roster().unwrap();
    let root = &roots[0];
    let node = keys(8);
    let issuer = roster.issuer(root.public.member_id(&ID)).unwrap();
    let mut body = DelegationBody {
        issuer: issuer.clone(),
        node_id: node.public.node_id(&ID),
        node_ml_dsa_pk: node.public,
        node_alias: "worker".into(),
        scope: DelegationScope::Worker,
        lan_endpoint_id: [3; 32],
        wan_endpoint_id: Some([4; 32]),
        serial: 9,
        stream_epoch: 5,
        issued_at_unix: 1,
        expires_at_unix: 1 + MAX_DELEGATION_SECS,
        allowed_targets: vec!["gpu".into()],
    };
    let grant = NodeDelegation::sign(body.clone(), root).unwrap();
    roundtrip(&grant);
    grant.verify(&roster, MAX_DELEGATION_SECS, &[]).unwrap();
    assert!(grant.verify(&roster, 0, &[]).is_err());
    assert!(grant.verify(&roster, 1 + MAX_DELEGATION_SECS, &[]).is_err());
    body.expires_at_unix += 1;
    assert!(NodeDelegation::sign(body.clone(), root).is_err());
    let overlong = NodeDelegation::issue(body.clone(), root).unwrap();
    assert!(overlong.verify(&roster, 1, &[]).is_err());
    let rev = NodeDelegationRevocation::sign(
        RevocationBody {
            issuer,
            serial: 9,
            node_id: body.node_id,
            effective_revision: 1,
            accepted_through_seq: Some(77),
        },
        root,
    )
    .unwrap();
    assert!(matches!(
        grant.verify(&roster, 1, &[rev]),
        Err(PqcError::Revoked)
    ));
}
#[test]
fn binary_qr_and_proof() {
    for (purpose, contact_hint) in [
        (QrPurpose::InviteTicket, ContactHint::None),
        (
            QrPurpose::WorkerPairing,
            ContactHint::IPv4Port([127, 0, 0, 1], 8080),
        ),
        (
            QrPurpose::MobileAdminRemote,
            ContactHint::RelayIdPort(65, 443),
        ),
    ] {
        let qr = QrCommitment {
            purpose,
            contact_hint,
            genesis_commitment: [0xab; 32],
            bootstrap_endpoint_id: [0xcd; 32],
            object_commitment: [0xef; 32],
            bootstrap_secret: [0x80; 32],
            expires_at_unix: 123456,
        };
        let mut bytes = qr.encode();
        assert_eq!(bytes.len(), 146);
        assert_eq!(&bytes[132..140], &123456u64.to_be_bytes());
        assert!(QrCommitment::decode(&bytes).unwrap() == qr);
        assert_eq!(qr.to_token().len(), 195);
        assert!(QrCommitment::from_token(&qr.to_token()).unwrap() == qr);
        let code = qr.matrix().unwrap();
        assert_eq!(code.version(), Version::Normal(10));
        assert_eq!(code.width(), 57);
        assert!(QrCommitment::decode(&bytes[..145]).is_err());
        bytes[3] = 0xff;
        assert!(QrCommitment::decode(&bytes).is_err());
    }
    let key = derive_bootstrap_proof_key(&[1; 32], &[2; 32]);
    assert_ne!(key, derive_bootstrap_proof_key(&[1; 32], &[3; 32]));
    let tag = bootstrap_proof_tag(&key, ProofRole::Dialer, b"bound");
    assert!(verify_bootstrap_proof(
        &key,
        ProofRole::Dialer,
        b"bound",
        &tag
    ));
    assert!(!verify_bootstrap_proof(
        &key,
        ProofRole::Listener,
        b"bound",
        &tag
    ));
    assert!(!verify_bootstrap_proof(
        &key,
        ProofRole::Dialer,
        b"other",
        &tag
    ));
    let sas = derive_sas_6digit(&[1; 48]);
    assert!(sas.len() == 6 && sas.bytes().all(|b| b.is_ascii_digit()));
}

#[test]
fn ordered_tree_vectors_and_all_paths() {
    // Reference roots from iterative pairwise SHA-384 with promotion of odd tails.
    for (n, expected) in [
        (
            1,
            "1dd6f7b457ad880d840d41c961283bab688e94e4b59359ea45686581e90feccea3c624b1226113f824f315eb60ae0a7c",
        ),
        (
            2,
            "6db45fc77cb74c73521b7443e51f07ee2ad6b78596cb50cc6b4f6a0399b59c97aedd12369ee23515f84715f1443e4a42",
        ),
        (
            3,
            "f7111b9b92af51d7385e409f9308d193ddafff815267b270cb50fbc5f9f8b6e0f464eca18fc203628dc83cd8e80b194d",
        ),
        (
            7,
            "d4106461fe9644b746963e85073baa102d8668d0c4a596e8aa04d5da079d542d3c54183a76b6b080ca750c1e7310f576",
        ),
        (
            24,
            "d8f0bbd835ce94544a04e4848b9d6ab9d0cf726e14c40e854a38b5eeb3a77ee1ee7ad62ca00e8bdbe6662ca85c44c76d",
        ),
    ] {
        let leaves: Vec<_> = (0..n).map(|i| vec![i]).collect();
        let root = merkle_root_sha384(&leaves);
        assert_eq!(hex::encode(root), expected);
        assert!(inclusion_proof(&leaves, leaves.len()).is_err());
        for (index, leaf) in leaves.iter().enumerate() {
            let mut proof = inclusion_proof(&leaves, index).unwrap();
            assert!(verify_inclusion_proof(leaf, &proof, &root));
            assert!(!verify_inclusion_proof(b"bad", &proof, &root));
            proof.siblings.push([0; 48]);
            assert!(!verify_inclusion_proof(leaf, &proof, &root));
            proof.siblings.pop();
            if let Some(first) = proof.siblings.first_mut() {
                first[0] ^= 1;
                assert!(!verify_inclusion_proof(leaf, &proof, &root));
            }
        }
    }
}
#[test]
fn signed_history() {
    let key = keys(3);
    let mut leaves = vec![vec![0], vec![1], vec![2]];
    let header = HistoryBatchHeader {
        collective_id: ID,
        writer_node_id: key.public.node_id(&ID),
        delegation_serial: 1,
        roster_revision: 4,
        epoch: 2,
        first_seq: 5,
        last_seq: 7,
        leaf_count: 3,
        coverage_start_unix: 100,
        coverage_end_unix: 200,
        merkle_root: merkle_root_sha384(&leaves),
        prev_seal_digest: Some([3; 48]),
    };
    let mut seal = SignedHistoryBatch::sign(header, &key).unwrap();
    roundtrip(&seal);
    seal.verify_leaves(&key.public, &leaves).unwrap();
    leaves.swap(0, 2);
    assert!(seal.verify_leaves(&key.public, &leaves).is_err());
    let digest = seal.seal_digest().unwrap();
    seal.body.prev_seal_digest = None;
    assert_ne!(digest, seal.seal_digest().unwrap());
    assert!(seal.verify(&key.public).is_err());
}
#[test]
fn release_pins_and_artifact_integrity() {
    let key = keys(4);
    let artifact = PlatformArtifact {
        os: "macos".into(),
        arch: "aarch64".into(),
        url: "https://example.org/build".into(),
        sha256: sha256_bytes(b"build"),
        size_bytes: 5,
    };
    assert!(artifact.matches(b"build"));
    assert!(!artifact.matches(b"other"));
    let mut release = SignedReleaseManifest::sign(
        ReleaseManifest {
            version: "1.0.0".into(),
            artifacts: vec![artifact],
        },
        &key,
    )
    .unwrap();
    roundtrip(&release);
    assert!(release.verify(&[]).is_err());
    assert!(release.verify(&[keys(7).public]).is_err());
    release
        .verify(&[keys(7).public, key.public.clone()])
        .unwrap();
    release.body.artifacts[0].url.push('x');
    assert!(release.verify(&[key.public]).is_err());
}
#[test]
fn signed_profile_and_strict_decode() {
    let root = keys(1);
    let profile = MemberProfile {
        collective_id: ID,
        member_id: root.public.member_id(&ID),
        display_name: "Alice".into(),
        avatar_hash: None,
        node_labels: Default::default(),
        household_tag: None,
        external_links: vec![],
        revision: 1,
        updated_at_unix: 10,
    };
    let signed = SignedMemberProfile::sign(profile, &root).unwrap();
    roundtrip(&signed);
    signed.verify(&root.public).unwrap();
    assert!(signed.verify(&keys(2).public).is_err());
    let mut bytes = signed.sealed_bytes().unwrap();
    assert_eq!(&bytes[..3], &[0x82, 0x84, 1]);
    bytes.splice(2..3, [0x18, 1]);
    assert!(decode_record::<SignedMemberProfile>(&bytes).is_err());
}
#[test]
fn onboarding_signatures_expiry_and_pairing_replay() {
    let (g, roots) = genesis(1);
    let roster = g.initial_roster().unwrap();
    let root = &roots[0];
    let issuer = roster.issuer(root.public.member_id(&ID)).unwrap();
    let secret = generate_bootstrap_secret().unwrap();
    let node = keys(2).public.node_id(&ID);
    let body = InviteTicket::new(issuer.clone(), node, [3; 32], &secret, 20).unwrap();
    let ticket = SignedInviteTicket::sign(body, root).unwrap();
    roundtrip(&ticket);
    let sealed = ticket.sealed_bytes().unwrap();
    let mut qr = QrCommitment {
        purpose: QrPurpose::InviteTicket,
        genesis_commitment: g.genesis_commitment_sha256().unwrap(),
        bootstrap_endpoint_id: [3; 32],
        object_commitment: object_commitment(&sealed),
        bootstrap_secret: secret,
        expires_at_unix: ticket.body.expires_at_unix as u64,
        contact_hint: ContactHint::None,
    };
    qr.verify_object(&g, &roster, &sealed, 21).unwrap();
    qr.expires_at_unix += 1;
    assert!(qr.verify_object(&g, &roster, &sealed, 21).is_err());
    qr.expires_at_unix -= 1;
    qr.bootstrap_secret[0] ^= 1;
    assert!(qr.verify_object(&g, &roster, &sealed, 21).is_err());
    ticket.verify(&roster, 21).unwrap();
    assert!(ticket.verify(&roster, 20 + 48 * 3600).is_err());
    let mut spent = BTreeSet::new();
    for scope in [DelegationScope::AdminRemote, DelegationScope::Worker] {
        let pair = SignedPairingOffer::sign(
            PairingOffer {
                issuer: issuer.clone(),
                admin_device_id: node,
                bootstrap_endpoint_id: [3; 32],
                nonce: random().unwrap(),
                bootstrap_secret_commitment: bootstrap_secret_commitment(&secret),
                scope,
                issued_at_unix: 10,
                expires_at_unix: 110,
            },
            root,
        )
        .unwrap();
        roundtrip(&pair);
        assert!(pair.verify(&roster, 110).is_err());
        pair.redeem(&roster, 20, &mut spent).unwrap();
        assert!(matches!(
            pair.redeem(&roster, 21, &mut spent),
            Err(PqcError::Replay)
        ));
    }
}

#[test]
fn invite_ticket_lifetime_limit() {
    let (g, roots) = genesis(1);
    let roster = g.initial_roster().unwrap();
    let root = &roots[0];
    let issuer = roster.issuer(root.public.member_id(&ID)).unwrap();
    let make = |now| {
        InviteTicket::new(
            issuer.clone(),
            keys(2).public.node_id(&ID),
            [3; 32],
            &[4; 32],
            now,
        )
    };
    assert!(matches!(make(-1), Err(PqcError::Time)));
    assert!(matches!(make(i64::MAX), Err(PqcError::Time)));
    let mut body = make(20).unwrap();
    assert_eq!(body.expires_at_unix, 20 + 48 * 3600);
    let ticket = SignedInviteTicket::sign(body.clone(), root).unwrap();
    ticket.verify(&roster, body.expires_at_unix - 1).unwrap();

    body.expires_at_unix += 1;
    assert!(matches!(
        SignedInviteTicket::sign(body.clone(), root),
        Err(PqcError::Time)
    ));
    // Simulate a correctly signed Invite Ticket from an older issuer.
    let overlong = SignedInviteTicket::issue(body, root).unwrap();
    assert!(matches!(overlong.verify(&roster, 21), Err(PqcError::Time)));
}

fn assert_transition_threshold(
    previous: &Roster,
    mut next: Roster,
    roots: &[MlDsa65KeyPair],
    threshold: usize,
) {
    next.revision += 1;
    let mut transition = RosterTransition::new(TransitionBody {
        previous_digest: previous.digest().unwrap(),
        previous_revision: previous.revision,
        next,
        effective_at_unix: 2,
        admission_nonce: None,
    });
    for key in &roots[..threshold - 1] {
        transition.vote(key).unwrap();
    }
    assert!(matches!(transition.verify(previous), Err(PqcError::Quorum)));
    let mut foreign = transition.clone();
    foreign.vote(&keys(99)).unwrap();
    assert!(matches!(foreign.verify(previous), Err(PqcError::Signature)));
    transition.vote(&roots[threshold - 1]).unwrap();
    transition.verify(previous).unwrap();
}

fn add_member(roster: &mut Roster, seed: u8) {
    let public_key = keys(seed).public;
    roster.members.insert(
        public_key.member_id(&ID),
        MemberRoot {
            generation: 1,
            public_key,
        },
    );
}

#[test]
fn pure_additions_use_previous_admission_policy() {
    let (g, roots) = genesis(4);
    let mut previous = g.initial_roster().unwrap();
    for (policy, threshold) in [
        (AdmissionPolicy::AnyMember, 1),
        (AdmissionPolicy::NVouchers(2), 2),
        (AdmissionPolicy::NVouchers(5), 4),
        (AdmissionPolicy::Majority, 3),
    ] {
        previous.admission_policy = policy;
        let mut next = previous.clone();
        add_member(&mut next, 99);
        assert_transition_threshold(&previous, next, &roots, threshold);
    }
}

#[test]
fn any_member_still_requires_both_votes_for_governance_changes() {
    let (g, roots) = genesis(2);
    let previous = g.initial_roster().unwrap();
    let id = roots[1].public.member_id(&ID);
    let mut next = previous.clone();
    next.members.remove(&id);
    assert_transition_threshold(&previous, next.clone(), &roots, 2);
    add_member(&mut next, 99);
    assert_transition_threshold(&previous, next.clone(), &roots, 2);
    add_member(&mut next, 98);
    assert_transition_threshold(&previous, next, &roots, 2);

    let mut next = previous.clone();
    add_member(&mut next, 99);
    next.members.get_mut(&id).unwrap().generation += 1;
    assert_transition_threshold(&previous, next.clone(), &roots, 2);
    next.members.get_mut(&id).unwrap().generation -= 1;
    next.admission_policy = AdmissionPolicy::NVouchers(1);
    assert_transition_threshold(&previous, next, &roots, 2);
}
